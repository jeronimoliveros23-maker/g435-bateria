//! Lectura de batería por el dongle 046D:0ACB (colección FFC0, report 6).
//! Lista CERRADA de mensajes: entrar/salir del puente, ¿conectado?, ver modo, poner modo 1, batería.
//! No hay ninguna función que permita enviar otra cosa.

use std::ffi::c_void;
use std::time::{Duration, Instant};
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Devices::HumanInterfaceDevice::*;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::IO::*;
use windows::Win32::System::Threading::*;
use windows::core::PCWSTR;

const REPORT: u8 = 6;
const FEATURE_LEN: usize = 64;
const OUTPUT_LEN: usize = 515;
const INPUT_LEN: usize = 8;
const ACK_OK: u8 = 0x5a;
const ACK_YA_DENTRO: u8 = 0xfe;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Metodo {
    /// Output report de 515 bytes (~15 ms por comando).
    Rapido,
    /// Feature report de 64 bytes (~425 ms por comando).
    Lento,
}

#[derive(Clone, Copy)]
enum Orden {
    Conectado,
    VerModo,
    PonerModo1,
    Bateria,
}

impl Orden {
    fn bytes(self, seq: u8) -> Vec<u8> {
        match self {
            Orden::Conectado => vec![0x50, 0x41, 0x0e, seq, 1, 0xe3],
            Orden::VerModo => vec![0x50, 0x41, 0x0e, seq, 1, 0xe0],
            Orden::PonerModo1 => vec![0x50, 0x41, 0x0e, seq, 2, 0xe1, 0x01],
            Orden::Bateria => vec![0x50, 0x41, 0x06, seq, 1, 0x00, 0x31],
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Fallo {
    SinDongle,
    Apagados,
    SinRespuesta,
    Windows(String),
}

impl From<windows::core::Error> for Fallo {
    fn from(e: windows::core::Error) -> Self {
        Fallo::Windows(e.message())
    }
}

type Res<T> = Result<T, Fallo>;

#[derive(Debug, Clone, Copy)]
pub struct Medida {
    pub mv: u16,
    /// Tiempo dentro del puente: es lo que dura el corte, más ~0,45 s de silencio al salir.
    #[allow(dead_code)] // se muestra en --leer-una-vez
    pub puente_ms: u32,
}

fn mensaje(metodo: Metodo, op: [u8; 2], cmd: &[u8]) -> Vec<u8> {
    let mut r = vec![0u8; if metodo == Metodo::Rapido { OUTPUT_LEN } else { FEATURE_LEN }];
    r[0] = REPORT;
    r[1..3].copy_from_slice(&op);
    if !cmd.is_empty() {
        r[3] = cmd.len() as u8;
        // el output report lleva la longitud en 16 bits; el feature report, en 8
        let ini = if metodo == Metodo::Rapido { 5 } else { 4 };
        r[ini..ini + cmd.len()].copy_from_slice(cmd);
    }
    r
}

fn leer_remoto(b: &[u8], cmd: u8) -> Option<u8> {
    b.windows(4).find(|w| w[..3] == [0x02, 0x00, cmd]).map(|w| w[3])
}

fn leer_mv(b: &[u8]) -> Option<u16> {
    b.windows(7).find_map(|w| {
        let mv = u16::from_le_bytes([w[5], w[6]]);
        (w[..3] == [0x07, 0x00, 0x06] && w[3] & 0x80 != 0 && w[4] == 0 && (2500..=4600).contains(&mv)).then_some(mv)
    })
}

fn buscar() -> Option<Vec<u16>> {
    unsafe {
        let guid = HidD_GetHidGuid();
        let info =
            SetupDiGetClassDevsW(Some(&guid), PCWSTR::null(), None, DIGCF_PRESENT | DIGCF_DEVICEINTERFACE).ok()?;
        let mut hallado = None;
        for i in 0.. {
            let mut iface =
                SP_DEVICE_INTERFACE_DATA { cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32, ..Default::default() };
            if SetupDiEnumDeviceInterfaces(info, None, &guid, i, &mut iface).is_err() {
                break;
            }
            let mut n = 0u32;
            let _ = SetupDiGetDeviceInterfaceDetailW(info, &iface, None, 0, Some(&mut n), None);
            if n < 8 {
                continue;
            }
            let mut buf = vec![0u64; (n as usize).div_ceil(8)];
            let d = buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
            (*d).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            if SetupDiGetDeviceInterfaceDetailW(info, &iface, Some(d), n, None, None).is_err() {
                continue;
            }
            let p = std::ptr::addr_of!((*d).DevicePath) as *const u16;
            let len = (0..).take_while(|&k| *p.add(k) != 0).count();
            let ruta = std::slice::from_raw_parts(p, len + 1).to_vec();
            if !String::from_utf16_lossy(&ruta).to_lowercase().contains("vid_046d&pid_0acb") {
                continue;
            }
            let Ok(h) = CreateFileW(
                PCWSTR(ruta.as_ptr()),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_FLAGS_AND_ATTRIBUTES(0),
                None,
            ) else {
                continue;
            };
            let mut pp = PHIDP_PREPARSED_DATA::default();
            let mut caps = HIDP_CAPS::default();
            let mut ok = false;
            if HidD_GetPreparsedData(h, &mut pp) {
                ok = HidP_GetCaps(pp, &mut caps).is_ok();
                let _ = HidD_FreePreparsedData(pp);
            }
            let _ = CloseHandle(h);
            if ok
                && caps.UsagePage == 0xffc0
                && caps.OutputReportByteLength as usize == OUTPUT_LEN
                && caps.FeatureReportByteLength as usize == FEATURE_LEN
            {
                hallado = Some(ruta);
                break;
            }
        }
        let _ = SetupDiDestroyDeviceInfoList(info);
        hallado
    }
}

/// ¿Está el dongle conectado? Solo pregunta a Windows; no le envía nada.
pub fn hay_dongle() -> bool {
    buscar().is_some()
}

struct Dongle {
    h: HANDLE,
    ev: HANDLE,
    seq: u8,
    metodo: Metodo,
}

impl Drop for Dongle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.ev);
            let _ = CloseHandle(self.h);
        }
    }
}

impl Dongle {
    fn abrir(metodo: Metodo) -> Res<Self> {
        let ruta = buscar().ok_or(Fallo::SinDongle)?;
        unsafe {
            let h = CreateFileW(
                PCWSTR(ruta.as_ptr()),
                (GENERIC_READ | GENERIC_WRITE).0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                None,
            )?;
            match CreateEventW(None, true, false, PCWSTR::null()) {
                Ok(ev) => Ok(Dongle { h, ev, seq: 1, metodo }),
                Err(e) => {
                    let _ = CloseHandle(h);
                    Err(e.into())
                }
            }
        }
    }

    /// Termina una operación solapada; None si venció el plazo (y ya quedó cancelada).
    fn esperar(&self, ov: &OVERLAPPED, inmediata: bool, ms: u32) -> Option<u32> {
        let mut n = 0u32;
        unsafe {
            if !inmediata && WaitForSingleObject(self.ev, ms) != WAIT_OBJECT_0 {
                let _ = CancelIoEx(self.h, Some(ov));
                let _ = GetOverlappedResult(self.h, ov, &mut n, true);
                return None;
            }
            GetOverlappedResult(self.h, ov, &mut n, true).ok()?;
        }
        Some(n)
    }

    fn entrada(&self, ms: u32) -> Option<[u8; INPUT_LEN]> {
        let mut b = [0u8; INPUT_LEN];
        let mut ov = OVERLAPPED { hEvent: self.ev, ..Default::default() };
        let r = unsafe { ReadFile(self.h, Some(&mut b), None, Some(&mut ov)) };
        if r.is_err() && unsafe { GetLastError() } != ERROR_IO_PENDING {
            return None;
        }
        self.esperar(&ov, r.is_ok(), ms)?;
        Some(b)
    }

    fn escribir(&self, r: &[u8]) -> Res<()> {
        unsafe {
            if self.metodo == Metodo::Lento {
                return if HidD_SetFeature(self.h, r.as_ptr() as *const c_void, r.len() as u32) {
                    Ok(())
                } else {
                    Err(windows::core::Error::from_thread().into())
                };
            }
            let mut ov = OVERLAPPED { hEvent: self.ev, ..Default::default() };
            let w = WriteFile(self.h, Some(r), None, Some(&mut ov));
            if w.is_err() && GetLastError() != ERROR_IO_PENDING {
                return Err(windows::core::Error::from_thread().into());
            }
            self.esperar(&ov, w.is_ok(), 1000).map(|_| ()).ok_or(Fallo::SinRespuesta)
        }
    }

    fn puente(&self, op: [u8; 2], cmd: &[u8]) -> Res<u8> {
        self.escribir(&mensaje(self.metodo, op, cmd))?;
        let fin = Instant::now() + Duration::from_millis(800);
        while Instant::now() < fin {
            if let Some(b) = self.entrada(100)
                && b[0] == REPORT
            {
                return Ok(b[1]);
            }
        }
        Err(Fallo::SinRespuesta)
    }

    fn respuesta(&self) -> Res<[u8; FEATURE_LEN]> {
        let mut b = [0u8; FEATURE_LEN];
        b[0] = REPORT;
        unsafe {
            if !HidD_GetFeature(self.h, b.as_mut_ptr() as *mut c_void, FEATURE_LEN as u32) {
                return Err(windows::core::Error::from_thread().into());
            }
        }
        Ok(b)
    }

    fn pedir<T>(&mut self, o: Orden, leer: impl Fn(&[u8]) -> Option<T>) -> Res<Option<T>> {
        let cmd = o.bytes(self.seq);
        self.seq += 1;
        if self.puente([0x04, 0x03], &cmd)? != ACK_OK {
            return Err(Fallo::SinRespuesta);
        }
        let fin = Instant::now() + Duration::from_millis(700);
        while Instant::now() < fin {
            let b = self.respuesta()?;
            if b[1] == 0xff {
                std::thread::sleep(Duration::from_millis(10));
            } else if let Some(v) = leer(&b) {
                return Ok(Some(v));
            }
        }
        Ok(None)
    }
}

/// Sale del puente pase lo que pase (error, pánico o salida temprana).
struct Sesion(Dongle);

impl Drop for Sesion {
    fn drop(&mut self) {
        for _ in 0..3 {
            if self.0.puente([0x08, 0x03], &[]).is_ok() {
                return;
            }
            std::thread::sleep(Duration::from_millis(60));
        }
    }
}

/// Una lectura completa. NO reintenta: quien llama decide cuándo volver a probar.
pub fn leer(metodo: Metodo) -> Res<Medida> {
    let d = Dongle::abrir(metodo)?;
    let t0 = Instant::now();
    // La sesión se crea antes de entrar: si el ACK de entrada se pierde, también sale.
    let mut s = Sesion(d);
    match s.0.puente([0x01, 0x03], &[])? {
        ACK_OK | ACK_YA_DENTRO => {}
        _ => return Err(Fallo::SinRespuesta),
    }
    for _ in 0..16 {
        if s.0.respuesta()?[1] == 0xff {
            break;
        }
    }
    // Batería nunca va primero: así se colgaba el dongle en las pruebas de deddroid.
    match s.0.pedir(Orden::Conectado, |b| leer_remoto(b, 0xe3))? {
        Some(1) => {}
        Some(_) => return Err(Fallo::Apagados),
        None => return Err(Fallo::SinRespuesta),
    }
    if s.0.pedir(Orden::VerModo, |b| leer_remoto(b, 0xe0))? != Some(1) {
        s.0.pedir(Orden::PonerModo1, |_| Some(()))?;
    }
    let n = if metodo == Metodo::Rapido { 3 } else { 1 };
    let mut v = Vec::new();
    for _ in 0..n {
        match s.0.pedir(Orden::Bateria, leer_mv)? {
            Some(mv) => v.push(mv),
            None => break,
        }
    }
    drop(s);
    v.sort_unstable();
    let mv = *v.get(v.len() / 2).ok_or(Fallo::SinRespuesta)?;
    Ok(Medida { mv, puente_ms: t0.elapsed().as_millis() as u32 })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }

    #[test]
    fn respuestas_reales_de_este_dongle() {
        // Capturadas el 2026-12-22
        assert_eq!(leer_mv(&hex("06504901c5a1aedf000700068400970e0000ffff")), Some(3735));
        assert_eq!(leer_remoto(&hex("0650490ec3000000000200e301ffff"), 0xe3), Some(1));
        assert_eq!(leer_remoto(&hex("0650490ec4000000000200e000ffff"), 0xe0), Some(0));
        // valor basura que da el dongle en modo 0
        assert_eq!(leer_mv(&hex("06504901c0d64300000700068200d2000000ffff")), None);
    }

    #[test]
    fn mensajes_identicos_a_los_probados() {
        let lento = mensaje(Metodo::Lento, [4, 3], &Orden::Bateria.bytes(4));
        assert_eq!(lento.len(), 64);
        assert_eq!(lento[..11], hex("0604030750410604010031")[..]);
        let rapido = mensaje(Metodo::Rapido, [4, 3], &Orden::Conectado.bytes(1));
        assert_eq!(rapido.len(), 515);
        assert_eq!(rapido[..11], hex("060403060050410e0101e3")[..]);
        assert_eq!(mensaje(Metodo::Lento, [8, 3], &[])[..4], [6, 8, 3, 0]);
    }
}
