//! Where the card opens: the remembered spot if a screen still shows it.
//! Physical pixels on Windows and Linux; points on macOS, where screens of different scale share no pixel grid.

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Debug, PartialEq, Clone, Copy)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    pub fn divided_by(self, scale: f64) -> Rect {
        let part = |n: f64| (n / scale).round();
        Rect {
            x: part(self.x.into()) as i32,
            y: part(self.y.into()) as i32,
            width: part(self.width.into()) as u32,
            height: part(self.height.into()) as u32,
        }
    }
}

/// How much of the card must still be on a screen, both ways, for the spot to count.
const GRIP: i64 = 40;

pub fn pick(saved: Option<Rect>, work_areas: &[Rect], fallback: Rect, min: (u32, u32)) -> Rect {
    let overlap = |a: i32, a_len: u32, b: i32, b_len: u32| {
        (i64::from(a) + i64::from(a_len)).min(i64::from(b) + i64::from(b_len)) - i64::from(a.max(b))
    };
    let reachable = |r: &Rect| {
        work_areas
            .iter()
            .any(|s| overlap(r.x, r.width, s.x, s.width) >= GRIP && overlap(r.y, r.height, s.y, s.height) >= GRIP)
    };
    let place = saved.filter(reachable).unwrap_or(fallback);
    Rect { width: place.width.max(min.0), height: place.height.max(min.1), ..place }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn r(x: i32, y: i32, width: u32, height: u32) -> Rect {
        Rect { x, y, width, height }
    }
    const SCREEN: [Rect; 1] = [r(0, 0, 1920, 1040)];
    const FALLBACK: Rect = r(1604, 16, 300, 220);
    const MIN: (u32, u32) = (220, 120);

    #[test]
    fn keeps_a_spot_that_is_on_screen() {
        assert_eq!(pick(Some(r(10, 10, 400, 300)), &SCREEN, FALLBACK, MIN), r(10, 10, 400, 300));
    }
    #[test]
    fn keeps_a_spot_on_a_screen_left_of_the_first() {
        let screens = [SCREEN[0], r(-1920, 0, 1920, 1040)];
        assert_eq!(pick(Some(r(-500, 10, 400, 300)), &screens, FALLBACK, MIN), r(-500, 10, 400, 300));
    }
    #[test]
    fn falls_back_when_nothing_was_saved() {
        assert_eq!(pick(None, &SCREEN, FALLBACK, MIN), FALLBACK);
    }
    #[test]
    fn falls_back_when_the_spot_is_off_every_screen() {
        for lost in [r(5000, 10, 400, 300), r(1900, 10, 400, 300), r(10, -290, 400, 300), r(i32::MAX, 0, u32::MAX, 300)] {
            assert_eq!(pick(Some(lost), &SCREEN, FALLBACK, MIN), FALLBACK, "{lost:?}");
        }
    }
    #[test]
    fn a_spot_means_the_same_whatever_the_scale_it_was_read_at() {
        assert_eq!(r(-6000, 200, 600, 441).divided_by(2.0), r(-3000, 100, 300, 221));
        assert_eq!(r(-3000, 100, 300, 221).divided_by(1.0), r(-3000, 100, 300, 221));
    }
    #[test]
    fn raises_a_size_below_the_minimum() {
        assert_eq!(pick(Some(r(10, 10, 50, 50)), &SCREEN, FALLBACK, MIN), r(10, 10, 220, 120));
    }
}
