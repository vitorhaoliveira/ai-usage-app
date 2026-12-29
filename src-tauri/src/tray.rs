use ai_usage_core::domain::{LimitWindow, duration, left_percent, left_text};
use tauri::{PhysicalPosition, PhysicalRect, PhysicalSize, image::Image};

const SIZE: u32 = 44;

/// Ring showing what is left, clockwise. Black with alpha: macOS recolors it (template).
pub fn ring(percent: Option<f64>, rgb: [u8; 3]) -> Image<'static> {
    let fill = percent.unwrap_or(0.0).clamp(0.0, 100.0) / 100.0;
    let center = f64::from(SIZE) / 2.0 - 0.5;
    let mut rgba = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let (dx, dy) = (f64::from(x) - center, f64::from(y) - center);
            let radius = dx.hypot(dy);
            let coverage = (4.0 - (radius - 14.0).abs()).clamp(0.0, 1.0);
            let turn = (dx.atan2(-dy) / std::f64::consts::TAU).rem_euclid(1.0);
            let strength = if turn < fill { 1.0 } else { 0.28 };
            rgba.extend(rgb);
            rgba.push((coverage * strength * 255.0).round() as u8);
        }
    }
    Image::new_owned(rgba, SIZE, SIZE)
}

/// Where a panel of `size` goes to sit by the pointer: centred on it, against the nearer of the
/// top and bottom edges of `area`, and never outside it.
pub fn beside(
    pointer: PhysicalPosition<i32>,
    area: &PhysicalRect<i32, u32>,
    size: PhysicalSize<u32>,
) -> PhysicalPosition<i32> {
    const GAP: i32 = 8;
    let (width, height) = (size.width.cast_signed(), size.height.cast_signed());
    let (area_width, area_height) = (
        area.size.width.cast_signed(),
        area.size.height.cast_signed(),
    );
    let (left, top) = (area.position.x + GAP, area.position.y + GAP);
    let right = (area.position.x + area_width - width - GAP).max(left);
    let bottom = (area.position.y + area_height - height - GAP).max(top);
    let above_middle = pointer.y < area.position.y + area_height / 2;
    PhysicalPosition::new(
        (pointer.x - width / 2).clamp(left, right),
        if above_middle { top } else { bottom },
    )
}

pub fn left(limit: &LimitWindow) -> f64 {
    f64::from(left_percent(limit.used_percent))
}

/// What is left or, when nothing is, how long until the reset.
pub fn title(limit: Option<(&LimitWindow, bool)>, now: i64) -> Option<String> {
    limit.map(|(l, stale)| match left_percent(l.used_percent) {
        0 => duration(l.resets_at - now),
        _ => left_text(l.used_percent, stale),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alpha(img: &Image, x: u32, y: u32) -> u8 {
        img.rgba()[((y * SIZE + x) * 4 + 3) as usize]
    }

    #[test]
    fn ring_fills_clockwise() {
        let img = ring(Some(50.0), [0; 3]);
        assert_eq!(alpha(&img, 36, 22), 255);
        assert!(alpha(&img, 7, 22) < 100);
        assert_eq!(alpha(&img, 22, 22), 0);
    }

    #[test]
    fn panel_opens_beside_the_pointer_and_inside_the_screen() {
        // A second monitor to the right, with a bar taking its top 30 pixels.
        let area = PhysicalRect {
            position: PhysicalPosition::new(1920, 30),
            size: PhysicalSize::new(1920, 1050),
        };
        let at = |x, y| {
            let spot = beside(
                PhysicalPosition::new(x, y),
                &area,
                PhysicalSize::new(340, 360),
            );
            (spot.x, spot.y)
        };
        assert_eq!(at(2900, 10), (2730, 38));
        assert_eq!(at(3830, 10), (3492, 38));
        assert_eq!(at(1925, 1075), (1928, 712));
        let huge = beside(
            PhysicalPosition::new(2900, 10),
            &area,
            PhysicalSize::new(4000, 4000),
        );
        assert_eq!((huge.x, huge.y), (1928, 38));
    }

    #[test]
    fn title_shows_what_is_left_or_the_wait() {
        let limit = |used| LimitWindow::new("x", "x", used, 2880, 9000);
        assert_eq!(title(None, 0), None);
        assert_eq!(
            title(Some((&limit(61.6), false)), 0).as_deref(),
            Some("38%")
        );
        assert_eq!(
            title(Some((&limit(61.6), true)), 0).as_deref(),
            Some("≤38%")
        );
        assert_eq!(
            title(Some((&limit(100.0), false)), 0).as_deref(),
            Some("48 min")
        );
    }
}
