//! Cálculo puro: voltaje -> porcentaje, margen, consumo aprendido y cuándo conviene leer.

use serde::{Deserialize, Serialize};

/// Curva de G435 Hub (MIT). La luz del propio audífono la corrige con `calibrar`.
const CURVA: [(f32, f32); 22] = [
    (4200., 100.), (4150., 95.), (4100., 90.), (4050., 85.), (4000., 80.), (3950., 75.), (3900., 70.),
    (3850., 62.), (3800., 55.), (3750., 41.), (3720., 34.), (3705., 29.), (3700., 27.), (3690., 17.),
    (3675., 11.), (3650., 9.), (3600., 7.), (3550., 5.), (3500., 4.), (3450., 2.), (3400., 1.), (3300., 0.),
];
const HORAS_LOGITECH: f32 = 18.0;
/// Subida de voltaje que solo se explica por una carga (el ruido llega a ~20 mV).
const SUBIDA_CARGA: u16 = 35;

pub fn curva(mv: f32) -> f32 {
    if mv >= CURVA[0].0 {
        return 100.;
    }
    for w in CURVA.windows(2) {
        let ((a, pa), (b, pb)) = (w[0], w[1]);
        if mv >= b {
            return pb + (mv - b) / (a - b) * (pa - pb);
        }
    }
    0.
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Luz {
    Verde,
    Roja,
    Parpadea,
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct ObsLuz {
    pub mv: u16,
    pub luz: Luz,
}

/// Desplazamiento en mV, el menor posible, que hace coincidir la curva con las luces vistas.
pub fn calibrar(obs: &[ObsLuz]) -> f32 {
    let costo = |s: i32| -> f32 {
        let luces: f32 = obs
            .iter()
            .map(|o| {
                let p = curva(o.mv as f32 + s as f32);
                let (lo, hi) = match o.luz {
                    Luz::Verde => (31., 100.),
                    Luz::Roja => (15., 30.),
                    Luz::Parpadea => (0., 14.),
                };
                (lo - p).max(p - hi).max(0.).powi(2)
            })
            .sum();
        luces + 0.01 * s.abs() as f32
    };
    (-150..=150).min_by(|a, b| costo(*a).total_cmp(&costo(*b))).unwrap_or(0) as f32
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Lectura {
    /// segundos desde 1970
    pub t: u64,
    pub mv: u16,
}

/// Descarga continua entre dos lecturas, con las horas de uso que hubo en medio.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Tramo {
    pub mv0: u16,
    pub mv1: u16,
    pub horas: f32,
    /// volumen medio, 0..1
    pub vol: f32,
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Base {
    pub pct: f32,
    pub sd: f32,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Memoria {
    pub lecturas: Vec<Lectura>,
    pub luces: Vec<ObsLuz>,
    pub tramos: Vec<Tramo>,
    pub actual: Option<Tramo>,
    pub base: Option<Base>,
    /// horas de uso desde la última lectura
    pub horas: f32,
    /// la última lectura subió: se cargaron o se están cargando
    pub subio: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Estimacion {
    pub pct: f32,
    pub margen: f32,
    pub horas: f32,
}

impl Memoria {
    fn medir(&self, mv: u16) -> Base {
        let s = calibrar(&self.luces);
        let x = mv as f32 + s;
        let pendiente = (curva(x + 10.) - curva(x - 10.)).abs() / 20.;
        let forma = if self.luces.len() >= 3 { 5. } else { 7. };
        Base { pct: curva(x), sd: ((pendiente * 12.).powi(2) + forma * forma).sqrt() }
    }

    /// Consumo en %/h = a + b·(vol − 0,6), con mucha confianza inicial en las 18 h oficiales.
    fn ajuste(&self) -> (f32, f32) {
        let (ma, va) = (100. / HORAS_LOGITECH, 1.5f32.powi(2));
        let vb = 1.5f32.powi(2);
        let (mut aa, mut ab, mut bb) = (1. / va, 0., 1. / vb);
        let (mut ya, mut yb) = (ma / va, 0.);
        for t in self.tramos.iter().chain(self.actual.iter()).filter(|t| t.horas >= 2.) {
            let caida = self.medir(t.mv0).pct - self.medir(t.mv1).pct;
            if caida <= 0. {
                continue;
            }
            let (r, x) = (caida / t.horas, t.vol - 0.6);
            let w = t.horas * t.horas / (2. * 7f32.powi(2));
            aa += w;
            ab += w * x;
            bb += w * x * x;
            ya += w * r;
            yb += w * x * r;
        }
        let det = aa * bb - ab * ab;
        ((ya * bb - yb * ab) / det, (yb * aa - ya * ab) / det)
    }

    pub fn consumo(&self, vol: f32) -> f32 {
        let (a, b) = self.ajuste();
        (a + b * (vol - 0.6)).clamp(2.5, 14.)
    }

    pub fn duracion_total(&self, vol: f32) -> f32 {
        100. / self.consumo(vol)
    }

    pub fn estimar(&self, vol: f32) -> Option<Estimacion> {
        let b = self.base?;
        let c = self.consumo(vol);
        let gasto = c * self.horas;
        let pct = (b.pct - gasto).clamp(0., 100.);
        let sd = (b.sd.powi(2) + (0.4 * gasto).powi(2)).sqrt();
        Some(Estimacion { pct, margen: (1.3 * sd).min(50.), horas: pct / c })
    }

    pub fn sumar_uso(&mut self, horas: f32, vol: f32) {
        self.horas += horas;
        if let Some(t) = &mut self.actual {
            let total = t.horas + horas;
            if total > 0. {
                t.vol = (t.vol * t.horas + vol * horas) / total;
            }
            t.horas = total;
        }
    }

    pub fn nueva_lectura(&mut self, l: Lectura, vol: f32) {
        let m = self.medir(l.mv);
        let previa = self.estimar(vol);
        let nuevo = Tramo { mv0: l.mv, mv1: l.mv, horas: 0., vol };
        self.subio = self.lecturas.last().is_some_and(|u| l.mv >= u.mv + SUBIDA_CARGA);
        match (previa, self.base) {
            (Some(e), Some(_)) if !self.subio => {
                let sp = e.margen / 1.3;
                if e.pct - m.pct > 3. * (sp * sp + m.sd * m.sd).sqrt() {
                    // cayó mucho más de lo previsto: se usaron sin que la app lo viera
                    self.base = Some(m);
                    self.actual = Some(nuevo);
                } else {
                    let k = sp * sp / (sp * sp + m.sd * m.sd);
                    // los errores de curva se repiten entre lecturas: el margen no baja de 5
                    let sd = ((1. - k) * sp * sp).sqrt().max(5.);
                    self.base = Some(Base { pct: (e.pct + k * (m.pct - e.pct)).min(e.pct + 3.), sd });
                    match &mut self.actual {
                        Some(t) => t.mv1 = l.mv,
                        None => self.actual = Some(nuevo),
                    }
                }
            }
            _ => {
                if let Some(t) = self.actual.take().filter(|t| t.horas >= 2.) {
                    self.tramos.push(t);
                    let n = self.tramos.len().saturating_sub(60);
                    self.tramos.drain(..n);
                }
                self.base = Some(m);
                self.actual = Some(nuevo);
            }
        }
        self.horas = 0.;
        self.lecturas.push(l);
        let n = self.lecturas.len().saturating_sub(1500);
        self.lecturas.drain(..n);
    }

    /// La persona dijo el color de la luz justo después de la última lectura.
    pub fn anotar_luz(&mut self, luz: Luz) {
        let Some(u) = self.lecturas.last().copied() else { return };
        self.luces.retain(|o| o.mv.abs_diff(u.mv) > 5);
        self.luces.push(ObsLuz { mv: u.mv, luz });
        self.base = Some(self.medir(u.mv));
    }

    pub fn conviene_preguntar_luz(&self) -> bool {
        self.luces.len() < 5
            && !self.subio
            && self.lecturas.last().is_some_and(|u| self.luces.iter().all(|o| o.mv.abs_diff(u.mv) > 25))
    }
}

/// Lo que se sabe del PC en este momento. Tiempos en segundos.
#[derive(Clone, Copy, Debug)]
pub struct Momento {
    pub automatico: bool,
    pub dongle: bool,
    pub silencio: u64,
    pub app_sonando: bool,
    pub microfono: bool,
    pub pantalla_completa: bool,
    /// desde el último sonido; None si no ha sonado nada desde que arrancó la app
    pub desde_audio: Option<u64>,
    pub desde_intento: Option<u64>,
    pub fallos: u32,
}

impl Momento {
    pub fn ocupado(&self) -> bool {
        self.app_sonando || self.microfono || self.pantalla_completa || self.silencio < 60
    }

    /// Ok si se puede leer sola ahora; si no, el motivo para mostrarlo en el menú.
    pub fn puede_leer(&self) -> Result<(), &'static str> {
        if !self.automatico {
            Err("lecturas automáticas apagadas")
        } else if !self.dongle {
            Err("dongle desconectado")
        } else if self.fallos >= 2 {
            Err("reconecta el dongle para seguir leyendo")
        } else if self.desde_intento.is_some_and(|s| s < 45 * 60) {
            Err("leída hace poco")
        } else if self.pantalla_completa {
            Err("esperando: hay un juego o pantalla completa")
        } else if self.microfono {
            Err("esperando: hay una app usando el micrófono")
        } else if self.app_sonando || self.silencio < 60 {
            Err("esperando un minuto de silencio")
        } else if self.desde_audio.is_none_or(|s| s > 20 * 60) {
            Err("esperando a que uses los audífonos")
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn l(mv: u16) -> Lectura {
        Lectura { t: 0, mv }
    }

    #[test]
    fn la_luz_roja_corrige_la_curva() {
        assert!(curva(3735.) > 35.);
        let s = calibrar(&[ObsLuz { mv: 3735, luz: Luz::Roja }]);
        let p = curva(3735. + s);
        assert!((15. ..=31.).contains(&p), "{p} con {s}");
        assert_eq!(calibrar(&[]), 0.);
        assert_eq!(calibrar(&[ObsLuz { mv: 4000, luz: Luz::Verde }]), 0.);
    }

    #[test]
    fn el_margen_crece_con_el_uso_y_baja_al_leer() {
        let mut m = Memoria::default();
        assert!(m.estimar(0.8).is_none());
        m.nueva_lectura(l(3900), 0.8);
        let a = m.estimar(0.8).unwrap();
        m.sumar_uso(5., 0.8);
        let b = m.estimar(0.8).unwrap();
        assert!(b.pct < a.pct - 15. && b.margen > a.margen);
        m.nueva_lectura(l(3800), 0.8);
        assert!(m.estimar(0.8).unwrap().margen < b.margen);
    }

    #[test]
    fn detecta_carga_y_no_sube_por_ruido() {
        let mut m = Memoria::default();
        m.nueva_lectura(l(3750), 0.8);
        let a = m.estimar(0.8).unwrap().pct;
        m.nueva_lectura(l(3765), 0.8);
        assert!(!m.subio && m.estimar(0.8).unwrap().pct <= a + 3.01);
        m.nueva_lectura(l(4090), 0.8);
        assert!(m.subio && m.estimar(0.8).unwrap().pct > 85.);
    }

    #[test]
    fn aprende_la_duracion_real() {
        // batería gastada: dura 12 h en vez de 18
        let mut m = Memoria::default();
        for _ in 0..4 {
            m.nueva_lectura(l(4150), 0.6);
            for mv in [4050, 3950, 3850, 3790] {
                m.sumar_uso(1.25, 0.6);
                m.nueva_lectura(l(mv), 0.6);
            }
        }
        let d = m.duracion_total(0.6);
        assert!((10. ..14.5).contains(&d), "{d}");
    }

    #[test]
    fn aprende_que_el_volumen_gasta() {
        let mut m = Memoria::default();
        for _ in 0..8 {
            m.tramos.push(Tramo { mv0: 4150, mv1: 3950, horas: 5., vol: 0.3 }); // 4 %/h
            m.tramos.push(Tramo { mv0: 4150, mv1: 3950, horas: 2.5, vol: 1.0 }); // 8 %/h
        }
        assert!(m.consumo(1.0) > m.consumo(0.3) + 0.5);
        assert_eq!(Memoria::default().duracion_total(1.0).round(), 18.);
    }

    #[test]
    fn nunca_lee_jugando_ni_en_llamada() {
        let libre = Momento {
            automatico: true, dongle: true, silencio: 61, app_sonando: false, microfono: false,
            pantalla_completa: false, desde_audio: Some(61), desde_intento: None, fallos: 0,
        };
        assert!(libre.puede_leer().is_ok());
        for m in [
            Momento { microfono: true, ..libre },
            Momento { pantalla_completa: true, ..libre },
            Momento { app_sonando: true, ..libre },
            Momento { silencio: 59, ..libre },
            Momento { automatico: false, ..libre },
            Momento { dongle: false, ..libre },
            Momento { fallos: 2, ..libre },
            Momento { desde_intento: Some(44 * 60), ..libre },
            Momento { desde_audio: None, ..libre },
            Momento { desde_audio: Some(21 * 60), ..libre },
        ] {
            assert!(m.puede_leer().is_err(), "{m:?}");
        }
    }
}
