//! Qué está pasando en el PC: sonido en los G435, apps con audio abierto, micrófono, juegos. Solo observa.

use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::*;
use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioMeterInformation};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::*;
use windows::core::{HSTRING, Interface, PCWSTR, PWSTR, w};

struct Salida {
    disp: IMMDevice,
    medidor: IAudioMeterInformation,
    vol: IAudioEndpointVolume,
}

#[derive(Default)]
pub struct Pc {
    enumerador: Option<IMMDeviceEnumerator>,
    salida: Option<Salida>,
}

fn nombre(d: &IMMDevice) -> String {
    unsafe {
        d.OpenPropertyStore(STGM_READ)
            .and_then(|s| s.GetValue(&PKEY_Device_FriendlyName))
            .map(|v| v.to_string())
            .unwrap_or_default()
    }
}

fn proceso(pid: u32) -> String {
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return format!("pid {pid}") };
        let mut b = [0u16; 512];
        let mut n = b.len() as u32;
        let r = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n);
        let _ = CloseHandle(h);
        if r.is_err() {
            return format!("pid {pid}");
        }
        let s = String::from_utf16_lossy(&b[..n as usize]);
        s.rsplit('\\').next().unwrap_or(&s).to_string()
    }
}

/// Programas con el audio abierto en un dispositivo, aunque estén callados. FxSound es solo
/// un intermediario: quien suena de verdad aparece en su salida virtual.
fn sesiones(d: &IMMDevice) -> Vec<String> {
    let mut v = Vec::new();
    unsafe {
        let Ok(g) = d.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else { return v };
        let Ok(e) = g.GetSessionEnumerator() else { return v };
        for i in 0..e.GetCount().unwrap_or(0) {
            let Ok(s) = e.GetSession(i) else { continue };
            if s.GetState() != Ok(AudioSessionStateActive) {
                continue;
            }
            let Ok(s2) = s.cast::<IAudioSessionControl2>() else { continue };
            if s2.IsSystemSoundsSession() == S_OK {
                continue;
            }
            let p = proceso(s2.GetProcessId().unwrap_or(0));
            if !p.to_lowercase().starts_with("fxsound") {
                v.push(p);
            }
        }
    }
    v
}

impl Pc {
    fn preparar(&mut self) -> Option<&IMMDeviceEnumerator> {
        if self.enumerador.is_none() {
            self.enumerador = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok() };
        }
        self.enumerador.as_ref()
    }

    /// Vuelve a buscar la salida de los G435 si se perdió.
    pub fn buscar_salida(&mut self) {
        if self.salida.is_some() {
            return;
        }
        let Some(e) = self.preparar() else { return };
        let hallada = unsafe {
            let Ok(c) = e.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) else { return };
            (0..c.GetCount().unwrap_or(0)).filter_map(|i| c.Item(i).ok()).find(|d| nombre(d).contains("G435")).and_then(
                |d| Some(Salida { medidor: d.Activate(CLSCTX_ALL, None).ok()?, vol: d.Activate(CLSCTX_ALL, None).ok()?, disp: d }),
            )
        };
        self.salida = hallada;
    }

    /// Nivel de sonido ahora mismo en los G435 (0..1). None si Windows no los ve.
    pub fn pico(&mut self) -> Option<f32> {
        let r = unsafe { self.salida.as_ref()?.medidor.GetPeakValue() };
        if r.is_err() {
            self.salida = None;
        }
        r.ok()
    }

    pub fn volumen(&self) -> Option<f32> {
        unsafe {
            let v = &self.salida.as_ref()?.vol;
            Some(if v.GetMute().ok()?.as_bool() { 0. } else { v.GetMasterVolumeLevelScalar().ok()? })
        }
    }

    pub fn apps_sonando(&mut self) -> Vec<String> {
        let mut v = self.salida.as_ref().map(|s| sesiones(&s.disp)).unwrap_or_default();
        if let Some(e) = self.preparar() {
            for rol in [eMultimedia, eCommunications] {
                if let Ok(d) = unsafe { e.GetDefaultAudioEndpoint(eRender, rol) } {
                    v.extend(sesiones(&d));
                }
            }
        }
        v.sort();
        v.dedup();
        v
    }

    /// Apps que están usando el micrófono de los G435, el predeterminado, o cualquiera según Windows.
    pub fn apps_microfono(&mut self) -> Vec<String> {
        let mut v = microfono_segun_windows();
        if let Some(e) = self.preparar() {
            unsafe {
                if let Ok(c) = e.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE) {
                    for d in (0..c.GetCount().unwrap_or(0)).filter_map(|i| c.Item(i).ok()) {
                        if nombre(&d).contains("G435") {
                            v.extend(sesiones(&d));
                        }
                    }
                }
                for rol in [eMultimedia, eCommunications] {
                    if let Ok(d) = e.GetDefaultAudioEndpoint(eCapture, rol) {
                        v.extend(sesiones(&d));
                    }
                }
            }
        }
        v.sort();
        v.dedup();
        v
    }
}

/// El mismo registro que enciende el icono de micrófono en la barra de tareas.
fn microfono_segun_windows() -> Vec<String> {
    const BASE: &str =
        "Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\microphone";
    let mut v = Vec::new();
    for ruta in [BASE.to_string(), format!("{BASE}\\NonPackaged")] {
        unsafe {
            let mut k = HKEY::default();
            if RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(&ruta), None, KEY_READ, &mut k) != ERROR_SUCCESS {
                continue;
            }
            for i in 0.. {
                let mut b = [0u16; 512];
                let mut n = b.len() as u32;
                if RegEnumKeyExW(k, i, Some(PWSTR(b.as_mut_ptr())), &mut n, None, None, None, None) != ERROR_SUCCESS {
                    break;
                }
                let leer = |valor: PCWSTR| -> Option<u64> {
                    let mut x = 0u64;
                    let mut t = 8u32;
                    let r = RegGetValueW(k, PCWSTR(b.as_ptr()), valor, RRF_RT_REG_QWORD, None, Some(&mut x as *mut _ as *mut _), Some(&mut t));
                    (r == ERROR_SUCCESS).then_some(x)
                };
                if leer(w!("LastUsedTimeStart")).is_some_and(|x| x > 0) && leer(w!("LastUsedTimeStop")) == Some(0) {
                    let s = String::from_utf16_lossy(&b[..n as usize]);
                    v.push(s.rsplit('#').next().unwrap_or(&s).to_string());
                }
            }
            let _ = RegCloseKey(k);
        }
    }
    v
}

/// Juego, presentación o cualquier ventana a pantalla completa.
pub fn pantalla_completa() -> bool {
    unsafe {
        matches!(
            SHQueryUserNotificationState(),
            Ok(QUNS_BUSY | QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE)
        )
    }
}

const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const VALOR: PCWSTR = w!("G435 Bateria");

pub fn arranca_con_windows() -> bool {
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN, VALOR, RRF_RT_REG_SZ, None, None, None) == ERROR_SUCCESS }
}

pub fn poner_arranque(si: bool) -> bool {
    unsafe {
        if !si {
            return RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, VALOR) == ERROR_SUCCESS;
        }
        let Ok(exe) = std::env::current_exe() else { return false };
        let s = HSTRING::from(format!("\"{}\"", exe.display()));
        let bytes = (s.len() as u32 + 1) * 2;
        RegSetKeyValueW(HKEY_CURRENT_USER, RUN, VALOR, REG_SZ.0, Some(s.as_ptr() as *const _), bytes) == ERROR_SUCCESS
    }
}
