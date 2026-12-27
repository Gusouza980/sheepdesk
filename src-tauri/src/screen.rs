//! O retrato da tela para a anotação rápida: só o monitor onde está o mouse, no instante do atalho.
//! Nada é gravado em disco aqui; a imagem só fica se a pessoa guardar a tarefa.

use tauri::AppHandle;

/// O mesmo limite das imagens das tarefas.
const BYTES_MAX: usize = 12 * 1024 * 1024;

pub struct Area {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

/// Fora da thread dos eventos: pergunta a ela onde está o mouse.
pub fn shot(app: &AppHandle) -> Result<Vec<u8>, String> {
    let fail = || ts!("Não deu para achar a tela.", "Could not find the screen.").to_string();
    let at = app.cursor_position().ok().and_then(|p| app.monitor_from_point(p.x, p.y).ok().flatten());
    let monitor = at.or_else(|| app.primary_monitor().ok().flatten()).ok_or_else(fail)?;
    let (at, size) = (monitor.position(), monitor.size());
    let (w, h, bgrx) = grab(&Area { x: at.x, y: at.y, w: size.width, h: size.height })?;
    pack(w, h, &bgrx)
}

/// PNG a partir de 4 bytes por ponto (azul, verde, vermelho e um sem uso). Se passar do limite, vai pela metade do tamanho.
fn pack(w: u32, h: u32, bgrx: &[u8]) -> Result<Vec<u8>, String> {
    if w == 0 || h == 0 || bgrx.len() < w as usize * h as usize * 4 {
        return Err(ts!("A tela não devolveu a imagem inteira.", "The screen did not return the whole image.").into());
    }
    let encode = |step: usize| -> Result<Vec<u8>, String> {
        let (w2, h2) = ((w as usize / step).max(1), (h as usize / step).max(1));
        let mut rgb = Vec::with_capacity(w2 * h2 * 3);
        for y in 0..h2 {
            for x in 0..w2 {
                let i = (y * step * w as usize + x * step) * 4;
                rgb.extend([bgrx[i + 2], bgrx[i + 1], bgrx[i]]);
            }
        }
        let mut out = Vec::new();
        let mut png = png::Encoder::new(&mut out, w2 as u32, h2 as u32);
        png.set_color(png::ColorType::Rgb);
        png.set_depth(png::BitDepth::Eight);
        png.set_compression(png::Compression::Fast);
        let mut writer = png.write_header().map_err(|e| e.to_string())?;
        writer.write_image_data(&rgb).map_err(|e| e.to_string())?;
        writer.finish().map_err(|e| e.to_string())?;
        Ok(out)
    };
    let full = encode(1)?;
    if full.len() <= BYTES_MAX { Ok(full) } else { encode(2) }
}

#[cfg(target_os = "linux")]
fn grab(a: &Area) -> Result<(u32, u32, Vec<u8>), String> {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{ConnectionExt, ImageFormat, ImageOrder};
    let bad = |e: String| tr!("Não deu para fotografar a tela: {e}", "Could not capture the screen: {e}");
    let (conn, n) = x11rb::connect(None).map_err(|e| bad(e.to_string()))?;
    let setup = conn.setup();
    let root = &setup.roots[n];
    // Fora da tela, o X recusa o pedido inteiro.
    let (x, y) = (a.x.clamp(0, root.width_in_pixels as i32 - 1), a.y.clamp(0, root.height_in_pixels as i32 - 1));
    let w = a.w.min(root.width_in_pixels as u32 - x as u32);
    let h = a.h.min(root.height_in_pixels as u32 - y as u32);
    let wide = setup.pixmap_formats.iter().any(|f| f.depth == root.root_depth && f.bits_per_pixel == 32);
    if !wide || root.root_depth != 24 || setup.image_byte_order != ImageOrder::LSB_FIRST {
        return Err(bad(ts!("formato de cor não suportado", "unsupported color format").into()));
    }
    let image = conn
        .get_image(ImageFormat::Z_PIXMAP, root.root, x as i16, y as i16, w as u16, h as u16, !0)
        .map_err(|e| bad(e.to_string()))?
        .reply()
        .map_err(|e| bad(e.to_string()))?;
    Ok((w, h, image.data))
}

#[cfg(windows)]
fn grab(a: &Area) -> Result<(u32, u32, Vec<u8>), String> {
    use windows::Win32::Graphics::Gdi::*;
    let (w, h) = (a.w as i32, a.h as i32);
    let mut data = vec![0u8; a.w as usize * a.h as usize * 4];
    // SAFETY: cada recurso criado é devolvido antes de sair, e `data` tem o tamanho que `info` descreve.
    let ok = unsafe {
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, w, h);
        let before = SelectObject(memory, bitmap.into());
        let copied = BitBlt(memory, 0, 0, w, h, Some(screen), a.x, a.y, SRCCOPY).is_ok();
        SelectObject(memory, before);
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                // Negativo: de cima para baixo.
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let lines = GetDIBits(memory, bitmap, 0, a.h, Some(data.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(memory);
        ReleaseDC(None, screen);
        copied && lines == h
    };
    if ok { Ok((a.w, a.h, data)) } else { Err(ts!("O Windows não deixou fotografar a tela.", "Windows did not allow capturing the screen.").into()) }
}

#[cfg(not(any(windows, target_os = "linux")))]
fn grab(_: &Area) -> Result<(u32, u32, Vec<u8>), String> {
    Err(ts!("Não dá para fotografar a tela neste sistema.", "Capturing the screen is not supported on this system.").into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn troca_as_cores_e_recusa_imagem_incompleta() {
        // Um ponto vermelho e um azul.
        let png = pack(2, 1, &[0, 0, 255, 0, 255, 0, 0, 0]).unwrap();
        let mut reader = png::Decoder::new(std::io::Cursor::new(png)).read_info().unwrap();
        let mut out = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut out).unwrap();
        assert_eq!(out, [255, 0, 0, 0, 0, 255]);
        assert!(pack(2, 2, &[0; 8]).is_err());
        assert!(pack(0, 0, &[]).is_err());
    }
}
