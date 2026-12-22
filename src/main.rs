#![cfg_attr(not(test), windows_subsystem = "windows")]
//! Batería de los Logitech G435 junto al reloj.

mod hid;
mod icono;
mod modelo;
mod pc;

use modelo::{Lectura, Luz, Memoria, Momento};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

const WM_ICONO: u32 = WM_APP + 1;
/// Tras 30 min sin sonido se supone que los audífonos se apagaron solos.
const SIGUEN_ENCENDIDOS: u64 = 30 * 60;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
struct Ajustes {
    automatico: bool,
    aviso_horas: f32,
    metodo_rapido: bool,
}

impl Default for Ajustes {
    fn default() -> Self {
        // La lectura automática se enciende a mano, después de una primera lectura correcta.
        Ajustes { automatico: false, aviso_horas: 4., metodo_rapido: false }
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Archivo {
    ajustes: Ajustes,
    memoria: Memoria,
    vol: f32,
    /// avisos ya dados en esta descarga: 0 ninguno, 1 bajo, 2 muy bajo
    avisado: u8,
}

fn carpeta() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("datos"))).unwrap_or_else(|| "datos".into())
}

fn cargar() -> Archivo {
    let ruta = carpeta().join("datos.json");
    let Ok(t) = std::fs::read_to_string(&ruta) else { return Archivo::default() };
    serde_json::from_str(&t).unwrap_or_else(|_| {
        // archivo dañado: se aparta en vez de perderlo
        let _ = std::fs::rename(&ruta, ruta.with_extension("dañado.json"));
        Archivo::default()
    })
}

fn guardar(a: &Archivo) {
    let ruta = carpeta().join("datos.json");
    let _ = std::fs::create_dir_all(carpeta());
    let tmp = ruta.with_extension("tmp");
    if let Ok(t) = serde_json::to_string(a)
        && std::fs::write(&tmp, t).is_ok()
    {
        let _ = std::fs::rename(&tmp, &ruta);
    }
}

fn ahora() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn hace(seg: u64) -> String {
    match seg / 60 {
        0 => "ahora mismo".into(),
        m @ 1..=59 => format!("hace {m} min"),
        m @ 60..=2879 => format!("hace {} h", (m + 30) / 60),
        m => format!("hace {} días", m / 1440),
    }
}

struct App {
    hwnd: HWND,
    a: Archivo,
    pc: pc::Pc,
    dongle: bool,
    ultimo_sonido: Option<Instant>,
    arranque: Instant,
    ultimo_tic: Instant,
    tics: u64,
    sonando: Vec<String>,
    microfono: Vec<String>,
    completa: bool,
    intento: Option<Instant>,
    fallos: u32,
    leyendo: Option<Receiver<Result<hid::Medida, hid::Fallo>>>,
    fue_manual: bool,
    problema: Option<&'static str>,
    icono: (String, u32),
    texto: String,
    al_pulsar_menu: bool,
}

thread_local!(static APP: RefCell<Option<App>> = const { RefCell::new(None) });

/// Presta la app un momento. Nunca se debe abrir un menú o mensaje dentro.
fn con<T>(f: impl FnOnce(&mut App) -> T) -> Option<T> {
    APP.with(|a| a.try_borrow_mut().ok().and_then(|mut a| a.as_mut().map(f)))
}

fn copiar<const N: usize>(dst: &mut [u16; N], s: &str) {
    let mut n = 0;
    for c in s.chars() {
        let mut b = [0u16; 2];
        let u = c.encode_utf16(&mut b);
        if n + u.len() >= N {
            break;
        }
        dst[n..n + u.len()].copy_from_slice(u);
        n += u.len();
    }
    dst[n] = 0;
}

impl App {
    fn nuevo(hwnd: HWND, a: Archivo) -> Self {
        let t = Instant::now();
        App {
            hwnd, a, pc: pc::Pc::default(), dongle: hid::hay_dongle(), ultimo_sonido: None, arranque: t, ultimo_tic: t,
            tics: 0, sonando: vec![], microfono: vec![], completa: false, intento: None, fallos: 0, leyendo: None,
            fue_manual: false, problema: None, icono: (String::new(), 0), texto: String::new(), al_pulsar_menu: false,
        }
    }

    fn momento(&self) -> Momento {
        let previa = self.a.memoria.lecturas.last().map(|l| ahora().saturating_sub(l.t));
        let intento = self.intento.map(|t| t.elapsed().as_secs());
        Momento {
            automatico: self.a.ajustes.automatico,
            dongle: self.dongle,
            silencio: self.ultimo_sonido.unwrap_or(self.arranque).elapsed().as_secs(),
            app_sonando: !self.sonando.is_empty(),
            microfono: !self.microfono.is_empty(),
            pantalla_completa: self.completa,
            desde_audio: self.ultimo_sonido.map(|t| t.elapsed().as_secs()),
            desde_intento: match (previa, intento) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            },
            fallos: self.fallos,
        }
    }

    fn mirar_pc(&mut self) {
        self.pc.buscar_salida();
        self.sonando = self.pc.apps_sonando();
        self.microfono = self.pc.apps_microfono();
        self.completa = pc::pantalla_completa();
    }

    fn tic(&mut self) {
        let dt = self.ultimo_tic.elapsed();
        self.ultimo_tic = Instant::now();
        self.tics += 1;
        if self.pc.pico().is_some_and(|p| p > 0.001) {
            self.ultimo_sonido = Some(Instant::now());
        }
        if self.tics % 5 == 1 {
            self.mirar_pc();
            let habia = std::mem::replace(&mut self.dongle, hid::hay_dongle());
            if self.dongle && !habia {
                self.fallos = 0;
                self.problema = None;
            }
        }
        if let Some(v) = self.pc.volumen() {
            self.a.vol = v;
        }
        // un salto grande significa que el PC estuvo suspendido: ese tiempo no cuenta como uso
        let en_uso = self.ultimo_sonido.is_some_and(|t| t.elapsed().as_secs() < SIGUEN_ENCENDIDOS);
        if self.dongle && en_uso && dt < Duration::from_secs(30) {
            self.a.memoria.sumar_uso(dt.as_secs_f32() / 3600., self.a.vol);
        }
        if let Some(r) = self.leyendo.as_ref().and_then(|c| c.try_recv().ok()) {
            self.leyendo = None;
            self.recibir(r);
        }
        if self.leyendo.is_none() && self.momento().puede_leer().is_ok() {
            // última comprobación, justo antes de cortar el audio
            self.mirar_pc();
            let callado = (0..5).all(|_| {
                std::thread::sleep(Duration::from_millis(20));
                self.pc.pico().is_some_and(|p| p <= 0.001)
            });
            if callado && self.momento().puede_leer().is_ok() {
                self.leer(false);
            }
        }
        self.avisar_si_toca();
        if self.tics % 300 == 0 {
            guardar(&self.a);
        }
        self.pintar();
    }

    fn leer(&mut self, manual: bool) {
        if self.leyendo.is_some() {
            return;
        }
        let metodo = if self.a.ajustes.metodo_rapido { hid::Metodo::Rapido } else { hid::Metodo::Lento };
        let (tx, rx) = channel();
        self.intento = Some(Instant::now());
        self.fue_manual = manual;
        std::thread::spawn(move || {
            let _ = tx.send(hid::leer(metodo));
        });
        self.leyendo = Some(rx);
    }

    fn recibir(&mut self, r: Result<hid::Medida, hid::Fallo>) {
        match r {
            Ok(m) => {
                self.fallos = 0;
                self.problema = None;
                self.a.memoria.nueva_lectura(Lectura { t: ahora(), mv: m.mv }, self.a.vol);
                if self.a.memoria.subio {
                    self.a.avisado = 0;
                }
                guardar(&self.a);
                if self.a.memoria.conviene_preguntar_luz() {
                    self.al_pulsar_menu = true;
                    self.globo(
                        "¿De qué color es la luz?",
                        "Pulsa una vez el botón de encendido y dímelo en el menú del icono. Así mido mejor tu batería.",
                    );
                }
            }
            Err(f) => {
                let (texto, consejo) = match &f {
                    hid::Fallo::Apagados => ("audífonos apagados", "Los audífonos están apagados."),
                    hid::Fallo::SinDongle => ("dongle desconectado", "No encuentro el dongle USB."),
                    _ => ("la última lectura falló", "No respondió. Si no oyes nada, desconecta el dongle y vuelve a conectarlo."),
                };
                if !matches!(f, hid::Fallo::Apagados | hid::Fallo::SinDongle) {
                    self.fallos += 1;
                }
                self.problema = Some(texto);
                if self.fue_manual || self.fallos == 2 {
                    self.globo("No pude leer la batería", consejo);
                }
            }
        }
    }

    fn avisar_si_toca(&mut self) {
        let Some(e) = self.a.memoria.estimar(self.a.vol) else { return };
        let nivel = if e.horas < 1.5 { 2 } else if e.horas < self.a.ajustes.aviso_horas { 1 } else { 0 };
        let m = self.momento();
        let recien_usados = m.desde_audio.is_some_and(|s| s < 15 * 60);
        if nivel > self.a.avisado && recien_usados && !m.ocupado() && self.leyendo.is_none() {
            self.a.avisado = nivel;
            guardar(&self.a);
            self.al_pulsar_menu = false;
            let titulo = if nivel == 2 { "Carga los G435 ahora" } else { "Buen momento para cargar los G435" };
            self.globo(titulo, &format!("Quedan unas {:.0} h ({:.0} % ±{:.0}).", e.horas.max(1.), e.pct, e.margen));
        }
    }

    fn datos_icono(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: self.hwnd, uID: 1, ..Default::default() }
    }

    fn globo(&self, titulo: &str, texto: &str) {
        let mut d = self.datos_icono();
        d.uFlags = NIF_INFO;
        d.dwInfoFlags = NIIF_NONE | NIIF_NOSOUND | NIIF_RESPECT_QUIET_TIME;
        copiar(&mut d.szInfoTitle, titulo);
        copiar(&mut d.szInfo, texto);
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &d);
        }
    }

    fn resumen(&self) -> String {
        if self.leyendo.is_some() {
            return "G435: leyendo…".into();
        }
        match self.a.memoria.estimar(self.a.vol) {
            None => "G435: todavía sin lecturas".into(),
            Some(e) => {
                let t = self.a.memoria.lecturas.last().map_or(String::new(), |l| hace(ahora().saturating_sub(l.t)));
                let carga = if self.a.memoria.subio && self.a.memoria.horas < 0.5 { " · cargando o recién cargados" } else { "" };
                format!("G435: {:.0} % ±{:.0} · unas {:.0} h\nLeído {t}{carga}", e.pct, e.margen, e.horas)
            }
        }
    }

    fn aspecto(&self) -> (String, u32) {
        match self.a.memoria.estimar(self.a.vol) {
            None => ("?".into(), icono::GRIS),
            Some(e) => {
                let color = if !self.dongle {
                    icono::GRIS
                } else if e.pct <= 15. || e.horas < 1.5 {
                    icono::ROJO
                } else if e.pct <= 30. || e.horas < self.a.ajustes.aviso_horas {
                    icono::AMBAR
                } else {
                    icono::VERDE
                };
                (format!("{:.0}", e.pct), color)
            }
        }
    }

    fn pintar(&mut self) {
        let (i, t) = (self.aspecto(), self.resumen());
        if i != self.icono || t != self.texto {
            self.icono = i;
            self.texto = t;
            self.enviar(NIM_MODIFY);
        }
    }

    fn enviar(&self, accion: NOTIFY_ICON_MESSAGE) {
        let mut d = self.datos_icono();
        d.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        d.uCallbackMessage = WM_ICONO;
        copiar(&mut d.szTip, &self.texto);
        unsafe {
            let n = GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForSystem()).max(16);
            let ic = icono::crear(&self.icono.0, self.icono.1, n);
            d.hIcon = ic.unwrap_or_default();
            let _ = Shell_NotifyIconW(accion, &d);
            if accion == NIM_ADD {
                d.Anonymous.uVersion = NOTIFYICON_VERSION_4;
                let _ = Shell_NotifyIconW(NIM_SETVERSION, &d);
            }
            if let Some(ic) = ic {
                let _ = DestroyIcon(ic);
            }
        }
    }

    fn historial(&self) -> Option<PathBuf> {
        let m = &self.a.memoria;
        let s = modelo::calibrar(&m.luces);
        let puntos: Vec<_> =
            m.lecturas.iter().map(|l| (l.t, l.mv, modelo::curva(l.mv as f32 + s).round() as i32)).collect();
        let largos = m.tramos.iter().chain(m.actual.iter()).filter(|t| t.horas >= 2.).count();
        let j = serde_json::json!({
            "resumen": self.resumen().replace('\n', " · "), "puntos": puntos, "tramos": largos,
            "duracion": m.duracion_total(self.a.vol).round(),
        });
        let ruta = carpeta().join("historial.html");
        std::fs::create_dir_all(carpeta()).ok()?;
        std::fs::write(&ruta, include_str!("historial.html").replace("/*DATOS*/", &j.to_string())).ok()?;
        Some(ruta)
    }
}

const LEER: usize = 1;
const HISTORIAL: usize = 2;
const SALIR: usize = 3;
const AUTO: usize = 4;
const ARRANQUE: usize = 5;
const LUZ: usize = 10;
const HORAS: usize = 20;

fn menu(hwnd: HWND) {
    let Some((estado, motivo, aj, luz)) = con(|a| {
        let motivo = match (a.problema, a.momento().puede_leer()) {
            (Some(p), _) => p.to_string(),
            (_, Err(m)) => format!("Lectura automática: {m}"),
            _ => "Lectura automática: lista".into(),
        };
        let reciente = a.a.memoria.lecturas.last().is_some_and(|l| ahora().saturating_sub(l.t) < 15 * 60);
        (a.resumen().replace('\n', " · "), motivo, a.a.ajustes.clone(), reciente)
    }) else {
        return;
    };
    unsafe {
        let (Ok(m), Ok(l), Ok(h)) = (CreatePopupMenu(), CreatePopupMenu(), CreatePopupMenu()) else { return };
        let poner = |m: HMENU, id: usize, t: &str, marca: bool, activo: bool| {
            let mut f = MF_STRING;
            if marca {
                f |= MF_CHECKED;
            }
            if !activo {
                f |= MF_GRAYED;
            }
            let _ = AppendMenuW(m, f, id, &HSTRING::from(t));
        };
        poner(m, 0, &estado, false, false);
        poner(m, 0, &motivo, false, false);
        let _ = AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
        poner(m, LEER, "Leer ahora (corta el audio un momento)", false, true);
        for (i, t) in ["Verde", "Roja", "Roja parpadeando"].iter().enumerate() {
            poner(l, LUZ + i, t, false, true);
        }
        let _ = AppendMenuW(m, MF_POPUP | if luz { MF_ENABLED } else { MF_GRAYED }, l.0 as usize, w!("La luz sale…"));
        poner(m, HISTORIAL, "Historial", false, true);
        let _ = AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
        poner(m, AUTO, "Leer sola cuando haya silencio", aj.automatico, true);
        for n in [2usize, 3, 4, 6, 8] {
            poner(h, HORAS + n, &format!("Menos de {n} horas"), aj.aviso_horas as usize == n, true);
        }
        let _ = AppendMenuW(m, MF_POPUP, h.0 as usize, w!("Avisarme cuando queden…"));
        poner(m, ARRANQUE, "Arrancar con Windows", pc::arranca_con_windows(), true);
        let _ = AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
        poner(m, SALIR, "Salir", false, true);
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        let _ = SetForegroundWindow(hwnd);
        let id = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY, p.x, p.y, None, hwnd, None).0 as usize;
        let _ = DestroyMenu(m);
        elegir(hwnd, id);
    }
}

fn elegir(hwnd: HWND, id: usize) {
    match id {
        LEER => {
            let ocupado = con(|a| {
                a.mirar_pc();
                a.momento().ocupado()
            });
            let seguir = ocupado != Some(true)
                || unsafe {
                    MessageBoxW(
                        Some(hwnd),
                        w!("Parece que estás escuchando algo, jugando o en una llamada.\n\nLeer la batería corta el sonido y el micrófono un momento. ¿Leer de todos modos?"),
                        w!("Batería G435"),
                        MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2 | MB_SETFOREGROUND,
                    ) == IDYES
                };
            if seguir {
                con(|a| a.leer(true));
            }
        }
        HISTORIAL => {
            if let Some(Some(r)) = con(|a| a.historial()) {
                unsafe {
                    ShellExecuteW(None, w!("open"), &HSTRING::from(r.as_os_str()), None, None, SW_SHOWNORMAL);
                }
            }
        }
        AUTO => {
            con(|a| {
                a.a.ajustes.automatico ^= true;
                guardar(&a.a);
            });
        }
        ARRANQUE => {
            pc::poner_arranque(!pc::arranca_con_windows());
        }
        SALIR => unsafe {
            let _ = DestroyWindow(hwnd);
        },
        i if (LUZ..LUZ + 3).contains(&i) => {
            con(|a| {
                a.a.memoria.anotar_luz([Luz::Verde, Luz::Roja, Luz::Parpadea][i - LUZ]);
                guardar(&a.a);
                a.pintar();
            });
        }
        i if (HORAS..HORAS + 10).contains(&i) => {
            con(|a| {
                a.a.ajustes.aviso_horas = (i - HORAS) as f32;
                a.a.avisado = 0;
                guardar(&a.a);
            });
        }
        _ => {}
    }
}

/// Guarda y, si hay una lectura en curso, espera a que salga del puente.
fn terminar() {
    con(|a| {
        if let Some(r) = a.leyendo.take()
            && let Ok(Ok(m)) = r.recv_timeout(Duration::from_secs(8))
        {
            a.a.memoria.nueva_lectura(Lectura { t: ahora(), mv: m.mv }, a.a.vol);
        }
        guardar(&a.a);
        a.enviar(NIM_DELETE);
    });
}

extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    thread_local!(static BARRA: u32 = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) });
    match msg {
        WM_TIMER => {
            con(App::tic);
        }
        WM_ICONO => match (lp.0 as u32) & 0xffff {
            // clic, Intro o clic derecho
            WM_CONTEXTMENU | 0x400 | 0x401 => menu(h),
            NIN_BALLOONUSERCLICK if con(|a| a.al_pulsar_menu) == Some(true) => menu(h),
            _ => {}
        },
        WM_ENDSESSION if wp.0 != 0 => terminar(),
        WM_DESTROY => {
            terminar();
            unsafe { PostQuitMessage(0) };
        }
        m if m == BARRA.with(|b| *b) => {
            con(|a| a.enviar(NIM_ADD));
        }
        _ => return unsafe { DefWindowProcW(h, msg, wp, lp) },
    }
    LRESULT(0)
}

/// Diagnóstico sin tocar el dongle: muestra lo que la app detecta.
fn estado() {
    let mut a = App::nuevo(HWND::default(), cargar());
    a.mirar_pc();
    let mut pico = 0f32;
    for _ in 0..50 {
        pico = pico.max(a.pc.pico().unwrap_or(-1.));
        std::thread::sleep(Duration::from_millis(20));
    }
    println!("dongle: {}\npico en 1 s: {pico:.4}\nvolumen: {:?}\nsonando: {:?}\nmicrofono: {:?}\npantalla completa: {}\n{}",
        a.dongle, a.pc.volumen(), a.sonando, a.microfono, a.completa, a.resumen());
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        match args.first().map(String::as_str) {
            Some("--estado") => return estado(),
            Some("--historial") => {
                println!("{:?}", App::nuevo(HWND::default(), cargar()).historial());
                return;
            }
            Some("--leer-una-vez") => {
                let m = if args.iter().any(|a| a == "rapido") { hid::Metodo::Rapido } else { hid::Metodo::Lento };
                println!("{m:?}: {:?}", hid::leer(m));
                return;
            }
            Some("--iconos") => {
                for (t, c) in [("?", icono::GRIS), ("8", icono::ROJO), ("28", icono::AMBAR), ("76", icono::VERDE), ("100", icono::VERDE)] {
                    for n in [16, 24, 32] {
                        println!("{t} {n} {:?}", icono::pixeles(t, c, n));
                    }
                }
                return;
            }
            _ => {}
        }
        let _unica = CreateMutexW(None, false, w!("Local\\G435BateriaUnica"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }
        let inst = GetModuleHandleW(None).unwrap_or_default().into();
        let clase = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: inst, lpszClassName: w!("G435Bateria"), ..Default::default() };
        RegisterClassW(&clase);
        let Ok(h) = CreateWindowExW(
            WINDOW_EX_STYLE(0), w!("G435Bateria"), w!("Batería G435"), WS_OVERLAPPED, 0, 0, 0, 0, None, None, Some(inst), None,
        ) else {
            return;
        };
        let mut app = App::nuevo(h, cargar());
        app.icono = app.aspecto();
        app.texto = app.resumen();
        app.enviar(NIM_ADD);
        APP.with(|a| *a.borrow_mut() = Some(app));
        SetTimer(Some(h), 1, 1000, None);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
}
