//! Pictures in and out of memory: icons, files, bitmaps.
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Premultiplied BGRA.
#[derive(Clone, PartialEq)]
pub struct Pixels {
    pub w: u32,
    pub h: u32,
    pub bgra: Vec<u8>,
}
impl std::fmt::Debug for Pixels {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}x{}", self.w, self.h)
    }
}

impl Pixels {
    pub fn rgba(&self) -> Vec<u8> {
        self.bgra.as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0], p[3]]).collect()
    }
    /// Shrink by averaging; used for colour extraction and blurring.
    pub fn shrink(&self, w: u32, h: u32) -> Pixels {
        let (w, h) = (w.clamp(1, self.w.max(1)), h.clamp(1, self.h.max(1)));
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            let (y0, y1) = (y * self.h / h, ((y + 1) * self.h / h).max(y * self.h / h + 1));
            for x in 0..w {
                let (x0, x1) = (x * self.w / w, ((x + 1) * self.w / w).max(x * self.w / w + 1));
                let mut s = [0u32; 4];
                for yy in y0..y1 {
                    for p in self.bgra[((yy * self.w + x0) * 4) as usize..((yy * self.w + x1) * 4) as usize].as_chunks::<4>().0 {
                        for i in 0..4 {
                            s[i] += p[i] as u32;
                        }
                    }
                }
                let n = (y1 - y0) * (x1 - x0);
                out.extend(s.map(|v| (v / n) as u8));
            }
        }
        Pixels { w, h, bgra: out }
    }
    /// Three box passes: close to a Gaussian and fast.
    pub fn blur(&mut self, radius: usize) {
        let (w, h) = (self.w as usize, self.h as usize);
        if w == 0 || h == 0 || radius == 0 {
            return;
        }
        let mut tmp = vec![0u8; self.bgra.len()];
        let pass = |src: &[u8], dst: &mut [u8], n: usize, lines: usize, step: usize, line: usize| {
            for l in 0..lines {
                let at = |i: isize| l * line + (i.clamp(0, n as isize - 1) as usize) * step;
                for c in 0..4 {
                    let r = radius as isize;
                    let mut sum: u32 = (-r..=r).map(|i| src[at(i) + c] as u32).sum();
                    for i in 0..n as isize {
                        dst[at(i) + c] = (sum / (2 * r as u32 + 1)) as u8;
                        sum = sum + src[at(i + r + 1) + c] as u32 - src[at(i - r) + c] as u32;
                    }
                }
            }
        };
        for _ in 0..3 {
            pass(&self.bgra, &mut tmp, w, h, 4, w * 4);
            pass(&tmp, &mut self.bgra, h, w, w * 4, 4);
        }
    }
}

pub(crate) fn wic() -> Result<IWICImagingFactory> {
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
}
fn copy_out(f: &IWICImagingFactory, src: &IWICBitmapSource, max: u32) -> Result<Pixels> {
    unsafe {
        let (mut w, mut h) = (0, 0);
        src.GetSize(&mut w, &mut h)?;
        if w == 0 || h == 0 {
            return Err(E_FAIL.into());
        }
        let mut src = src.clone();
        if max > 0 && w.max(h) > max {
            let k = max as f64 / w.max(h) as f64;
            (w, h) = (((w as f64 * k) as u32).max(1), ((h as f64 * k) as u32).max(1));
            let s = f.CreateBitmapScaler()?;
            s.Initialize(&src, w, h, WICBitmapInterpolationModeFant)?;
            src = s.cast()?;
        }
        let c = f.CreateFormatConverter()?;
        c.Initialize(&src, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let mut bgra = vec![0u8; w as usize * h as usize * 4];
        c.CopyPixels(std::ptr::null(), w * 4, &mut bgra)?;
        Ok(Pixels { w, h, bgra })
    }
}
/// Decode a picture file, scaled down so that its longer side is at most `max` (0: as it is).
pub fn load(path: &str, max: u32) -> Result<Pixels> {
    unsafe {
        let f = wic()?;
        let d = f.CreateDecoderFromFilename(&HSTRING::from(path), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
        // Icon files hold several sizes; take the biggest.
        let mut best: Option<(u32, IWICBitmapFrameDecode)> = None;
        for i in 0..d.GetFrameCount()?.min(16) {
            let fr = d.GetFrame(i)?;
            let (mut w, mut h) = (0, 0);
            fr.GetSize(&mut w, &mut h)?;
            if best.as_ref().is_none_or(|b| w > b.0) {
                best = Some((w, fr));
            }
        }
        let (_, fr) = best.ok_or(Error::from(E_FAIL))?;
        copy_out(&f, &fr.cast()?, max)
    }
}
pub fn decode(bytes: &[u8], max: u32) -> Result<Pixels> {
    unsafe {
        let f = wic()?;
        let s = f.CreateStream()?;
        s.InitializeFromMemory(bytes)?;
        let d = f.CreateDecoderFromStream(&s, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
        copy_out(&f, &d.GetFrame(0)?.cast()?, max)
    }
}
pub fn save_png(path: &std::path::Path, p: &Pixels) -> Result<()> {
    unsafe {
        let f = wic()?;
        let bmp = f.CreateBitmapFromMemory(p.w, p.h, &GUID_WICPixelFormat32bppPBGRA, p.w * 4, &p.bgra)?;
        let c = f.CreateFormatConverter()?;
        c.Initialize(&bmp, &GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let s = f.CreateStream()?;
        s.InitializeFromFilename(&HSTRING::from(path.as_os_str()), GENERIC_WRITE.0)?;
        let e = f.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        e.Initialize(&s, WICBitmapEncoderNoCache)?;
        let mut fr = None;
        e.CreateNewFrame(&mut fr, std::ptr::null_mut())?;
        let fr = fr.ok_or(Error::from(E_FAIL))?;
        fr.Initialize(None)?;
        fr.SetSize(p.w, p.h)?;
        let mut fmt = GUID_WICPixelFormat32bppBGRA;
        fr.SetPixelFormat(&mut fmt)?;
        fr.WriteSource(&c, std::ptr::null())?;
        fr.Commit()?;
        e.Commit()
    }
}

/// Pixels of a GDI bitmap. Frees nothing.
pub fn from_hbitmap(b: HBITMAP) -> Option<Pixels> {
    unsafe {
        let mut m = BITMAP::default();
        if GetObjectW(b.into(), size_of::<BITMAP>() as i32, Some(&mut m as *mut _ as _)) == 0 || m.bmWidth <= 0 || m.bmHeight == 0 {
            return None;
        }
        let (w, h) = (m.bmWidth, m.bmHeight.abs());
        let mut bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() },
            ..Default::default()
        };
        let mut bgra = vec![0u8; w as usize * h as usize * 4];
        let dc = GetDC(None);
        let n = GetDIBits(dc, b, 0, h as u32, Some(bgra.as_mut_ptr() as _), &mut bi, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        (n != 0).then_some(Pixels { w: w as u32, h: h as u32, bgra })
    }
}
fn premultiply(p: &mut Pixels) {
    for q in p.bgra.as_chunks_mut::<4>().0 {
        let a = q[3] as u32;
        for c in &mut q[..3] {
            *c = (*c as u32 * a / 255) as u8;
        }
    }
}
pub fn from_hicon(icon: HICON) -> Option<Pixels> {
    unsafe {
        let mut i = ICONINFO::default();
        GetIconInfo(icon, &mut i).ok()?;
        let color = (!i.hbmColor.is_invalid()).then(|| from_hbitmap(i.hbmColor)).flatten();
        let mask = from_hbitmap(i.hbmMask);
        let _ = DeleteObject(i.hbmColor.into());
        let _ = DeleteObject(i.hbmMask.into());
        let mut p = color?;
        if p.bgra.as_chunks::<4>().0.iter().all(|q| q[3] == 0) {
            // An old icon without alpha: the mask says what is transparent.
            let m = mask?;
            for (q, m) in p.bgra.as_chunks_mut::<4>().0.iter_mut().zip(m.bgra.as_chunks::<4>().0) {
                q[3] = if m[0] == 0 { 255 } else { 0 };
            }
        }
        premultiply(&mut p);
        Some(p)
    }
}
/// Trim transparent margins, so icons from different sources end up the same size.
pub fn trim(p: Pixels) -> Pixels {
    let (w, h) = (p.w as usize, p.h as usize);
    let on = |x: usize, y: usize| p.bgra[(y * w + x) * 4 + 3] > 12;
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for y in 0..h {
        for x in 0..w {
            if on(x, y) {
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
            }
        }
    }
    if x1 <= x0 {
        return p;
    }
    // Keep it square and centred.
    let s = (x1 - x0).max(y1 - y0);
    if s * 100 >= w.max(h) * 92 {
        return p;
    }
    let (cx, cy) = (x0 + x1, y0 + y1);
    let mut out = vec![0u8; s * s * 4];
    for y in 0..s {
        for x in 0..s {
            let (sx, sy) = ((cx + 2 * x) as isize - s as isize, (cy + 2 * y) as isize - s as isize);
            let (sx, sy) = (sx / 2, sy / 2);
            if sx >= 0 && sy >= 0 && (sx as usize) < w && (sy as usize) < h {
                let i = (sy as usize * w + sx as usize) * 4;
                out[(y * s + x) * 4..][..4].copy_from_slice(&p.bgra[i..i + 4]);
            }
        }
    }
    Pixels { w: s as u32, h: s as u32, bgra: out }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn trimming_keeps_the_drawing() {
        let mut p = Pixels { w: 32, h: 32, bgra: vec![0; 32 * 32 * 4] };
        for y in 12..20 {
            for x in 8..24 {
                p.bgra[(y * 32 + x) * 4 + 3] = 255;
            }
        }
        let t = trim(p);
        assert_eq!((t.w, t.h), (16, 16));
        assert_eq!(t.bgra.as_chunks::<4>().0.iter().filter(|q| q[3] == 255).count(), 8 * 16);
    }
    #[test]
    fn blur_keeps_brightness() {
        let mut p = Pixels { w: 40, h: 20, bgra: vec![100; 40 * 20 * 4] };
        p.blur(6);
        assert!(p.bgra.iter().all(|v| *v == 100));
        assert_eq!(p.shrink(4, 4).bgra, vec![100; 64]);
    }
}

/// How round the corners of a tile are, as a part of its side.
const ROUND: f32 = 0.235;
/// The side of a square that looks as large as a circle of the same width as the whole picture.
const TILE: f32 = 0.886;

/// Icons as a set: without empty margins, all of them equally heavy to the eye, and full square tiles with round corners.
/// Nothing is scaled here, only cut and padded, so they stay as sharp as they were.
pub fn neat(p: Pixels) -> Pixels {
    let (w, h) = (p.w as usize, p.h as usize);
    let alpha = |x: usize, y: usize| p.bgra[(y * w + x) * 4 + 3];
    let seen = |x: usize, y: usize| alpha(x, y) > 24;
    let cols: Vec<usize> = (0..w).filter(|x| (0..h).any(|y| seen(*x, y))).collect();
    let rows: Vec<usize> = (0..h).filter(|y| (0..w).any(|x| seen(x, *y))).collect();
    let (Some(x0), Some(x1), Some(y0), Some(y1)) = (cols.first(), cols.last(), rows.first(), rows.last()) else { return p };
    let (x0, y0, cw, ch) = (*x0, *y0, x1 - x0 + 1, y1 - y0 + 1);
    let side = cw.max(ch);
    if side < 8 {
        return p;
    }
    // How much of the square around it is filled: all of it by a tile, three quarters by a circle.
    let sum: u64 = (y0..y0 + ch).flat_map(|y| (x0..x0 + cw).map(move |x| (x, y))).map(|(x, y)| alpha(x, y) as u64).sum();
    let filled = sum as f32 / 255.0 / (side * side) as f32;
    let part = (std::f32::consts::FRAC_PI_4 / filled.max(0.01)).sqrt().clamp(TILE, 1.0);
    // A tile is square, and solid right into its corners. What has corners of its own keeps them.
    let e = side / 32;
    let solid = |x: usize, y: usize| alpha(x0 + x, y0 + y) > 235;
    let tile = cw.abs_diff(ch) * 16 <= side && [(e, e), (cw - 1 - e, e), (e, ch - 1 - e), (cw - 1 - e, ch - 1 - e)].iter().all(|(x, y)| solid(*x, *y)) && filled > 0.93;

    // The same parity as what goes into it, so that it is exactly in the middle.
    let n = ((side as f32 / part).round() as usize).max(side);
    let n = n + (n - side) % 2;
    let (left, top) = ((n - cw) / 2, (n - ch) / 2);
    let mut out = vec![0u8; n * n * 4];
    let (hw, hh) = (cw as f32 / 2.0, ch as f32 / 2.0);
    let r = side as f32 * ROUND;
    for y in 0..ch {
        for x in 0..cw {
            let from = ((y0 + y) * w + x0 + x) * 4;
            let to = ((top + y) * n + left + x) * 4;
            let mut k = 1.0f32;
            if tile {
                // How far outside of the rounded shape the middle of this pixel is.
                let (dx, dy) = ((x as f32 + 0.5 - hw).abs() - (hw - r), (y as f32 + 0.5 - hh).abs() - (hh - r));
                if dx > 0.0 && dy > 0.0 {
                    k = (r - dx.hypot(dy) + 0.5).clamp(0.0, 1.0);
                }
            }
            for i in 0..4 {
                out[to + i] = (p.bgra[from + i] as f32 * k).round() as u8;
            }
        }
    }
    Pixels { w: n as u32, h: n as u32, bgra: out }
}

#[cfg(test)]
mod neat_tests {
    use super::*;
    /// A picture of `n` pixels a side, solid wherever `f` says so.
    fn drawn(n: usize, f: impl Fn(f32, f32) -> bool) -> Pixels {
        let bgra = (0..n * n).flat_map(|i| if f((i % n) as f32 + 0.5, (i / n) as f32 + 0.5) { [40, 80, 200, 255] } else { [0; 4] }).collect();
        Pixels { w: n as u32, h: n as u32, bgra }
    }
    fn alpha(p: &Pixels, x: u32, y: u32) -> u8 {
        p.bgra[((y * p.w + x) * 4 + 3) as usize]
    }
    /// Its width, as a part of the picture.
    fn width(p: &Pixels) -> f32 {
        (0..p.w).filter(|x| (0..p.h).any(|y| alpha(p, *x, y) > 128)).count() as f32 / p.w as f32
    }
    #[test]
    fn tiles_get_round_corners_and_the_weight_of_a_circle() {
        let tile = neat(drawn(64, |_, _| true));
        let edge = (tile.w - 64) / 2;
        assert_eq!((alpha(&tile, edge, edge), alpha(&tile, edge + 3, edge + 3)), (0, 0));
        assert_eq!((alpha(&tile, tile.w / 2, edge), alpha(&tile, tile.w / 2, tile.h / 2)), (255, 255));
        let circle = neat(drawn(64, |x, y| (x - 32.0).hypot(y - 32.0) < 32.0));
        assert!((width(&tile) - TILE).abs() < 0.02 && width(&circle) > 0.97, "{} {}", width(&tile), width(&circle));
    }
    #[test]
    fn margins_make_no_difference() {
        let tile = neat(drawn(64, |x, y| (10.0..50.0).contains(&x) && (12.0..52.0).contains(&y)));
        assert!((width(&tile) - TILE).abs() < 0.03, "{}", width(&tile));
        assert_eq!(alpha(&tile, tile.w / 2, tile.h / 2), 255);
    }
    #[test]
    fn other_shapes_keep_their_corners() {
        // A folder: wider than high, with square corners.
        let folder = neat(drawn(64, |_, y| (10.0..54.0).contains(&y)));
        assert_eq!((alpha(&folder, 0, folder.h / 2 - 21), width(&folder)), (255, 1.0));
        // Corners of its own.
        let own = drawn(64, |x, y| !(x < 6.0 && y < 6.0));
        assert_eq!(neat(own).bgra.as_chunks::<4>().0.iter().filter(|p| p[3] > 0).count(), 64 * 64 - 36);
        // Nothing to see at all.
        let none = drawn(16, |_, _| false);
        assert_eq!(neat(none.clone()), none);
    }
}
