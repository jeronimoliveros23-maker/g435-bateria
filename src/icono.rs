//! Dibuja el número en el icono: fondo de color redondeado y cifras blancas.

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

pub const VERDE: u32 = 0x1b7f3b;
pub const AMBAR: u32 = 0xb45f06;
pub const ROJO: u32 = 0xc62828;
pub const GRIS: u32 = 0x5f6368;

/// Píxeles BGRA (alfa premultiplicado no necesario para iconos), de arriba abajo.
pub fn pixeles(texto: &str, color: u32, n: i32) -> Vec<u32> {
    unsafe {
        let dc = CreateCompatibleDC(None);
        let bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: n,
                biHeight: -n,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut p = std::ptr::null_mut();
        let Ok(bmp) = CreateDIBSection(Some(dc), &bi, DIB_RGB_COLORS, &mut p, None, 0) else {
            let _ = DeleteDC(dc);
            return vec![0; (n * n) as usize];
        };
        let vb = SelectObject(dc, bmp.into());
        let alto = if texto.chars().count() > 2 { n * 11 / 16 } else { n * 15 / 16 };
        let f = CreateFontW(
            -alto, 0, 0, 0, FW_BOLD.0 as i32, 0, 0, 0, DEFAULT_CHARSET, OUT_TT_PRECIS, CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY, 0, w!("Segoe UI Semibold Condensed"),
        );
        let vf = SelectObject(dc, f.into());
        SetTextColor(dc, COLORREF(0xffffff));
        SetBkMode(dc, TRANSPARENT);
        let mut t: Vec<u16> = texto.encode_utf16().collect();
        let mut medida = SIZE::default();
        let _ = GetTextExtentPoint32W(dc, &t, &mut medida);
        // si no cabe a lo ancho, se estrecha la fuente
        let f2 = if medida.cx > n - 1 {
            let mut m = TEXTMETRICW::default();
            let _ = GetTextMetricsW(dc, &mut m);
            let g = CreateFontW(
                -alto, m.tmAveCharWidth * (n - 1) / medida.cx, 0, 0, FW_BOLD.0 as i32, 0, 0, 0, DEFAULT_CHARSET,
                OUT_TT_PRECIS, CLIP_DEFAULT_PRECIS, ANTIALIASED_QUALITY, 0, w!("Segoe UI"),
            );
            SelectObject(dc, g.into());
            Some(g)
        } else {
            None
        };
        let mut r = RECT { left: 0, top: 0, right: n, bottom: n };
        DrawTextW(dc, &mut t, &mut r, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOCLIP);
        let _ = GdiFlush();
        let gris = std::slice::from_raw_parts(p as *const u32, (n * n) as usize).to_vec();
        SelectObject(dc, vf);
        SelectObject(dc, vb);
        let _ = DeleteObject(f.into());
        if let Some(g) = f2 {
            let _ = DeleteObject(g.into());
        }
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(dc);

        let radio = n as f32 * 0.22;
        gris.iter()
            .enumerate()
            .map(|(i, px)| {
                let (x, y) = ((i as i32 % n) as f32 + 0.5, (i as i32 / n) as f32 + 0.5);
                let lado = n as f32;
                let dx = (radio - x).max(x - (lado - radio)).max(0.);
                let dy = (radio - y).max(y - (lado - radio)).max(0.);
                let borde = (radio + 0.5 - (dx * dx + dy * dy).sqrt()).clamp(0., 1.);
                let a = (px & 0xff) as f32 / 255.;
                let c = |s: u32| {
                    let base = ((color >> s) & 0xff) as f32;
                    ((base + (255. - base) * a) as u32) << s
                };
                ((borde * 255.) as u32) << 24 | c(16) | c(8) | c(0)
            })
            .collect()
    }
}

pub fn crear(texto: &str, color: u32, n: i32) -> Option<HICON> {
    let px = pixeles(texto, color, n);
    unsafe {
        let c = CreateBitmap(n, n, 1, 32, Some(px.as_ptr() as *const _));
        let mascara = vec![0u8; (((n + 15) / 16 * 2) * n) as usize];
        let m = CreateBitmap(n, n, 1, 1, Some(mascara.as_ptr() as *const _));
        let i = CreateIconIndirect(&ICONINFO { fIcon: true.into(), xHotspot: 0, yHotspot: 0, hbmMask: m, hbmColor: c });
        let _ = DeleteObject(c.into());
        let _ = DeleteObject(m.into());
        i.ok()
    }
}
