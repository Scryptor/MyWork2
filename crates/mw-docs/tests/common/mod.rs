/// Распознаёт все QR-коды на белом листе и сортирует их содержимое.
#[allow(clippy::expect_used)]
pub fn decode_all(png: &[u8]) -> Vec<String> {
    let page = image::load_from_memory(png).expect("PNG").to_luma_alpha8();
    let (w, h) = (page.width() as usize, page.height() as usize);
    let mut image = rqrr::PreparedImage::prepare_from_greyscale(w, h, |x, y| {
        let [luma, alpha] = page.get_pixel(x as u32, y as u32).0;
        let ink = (255 - u16::from(luma)) * u16::from(alpha) / 255;
        (255 - ink) as u8
    });
    let mut found: Vec<String> = image
        .detect_grids()
        .iter()
        .map(|grid| grid.decode().expect("QR-код").1)
        .collect();
    found.sort();
    found
}
