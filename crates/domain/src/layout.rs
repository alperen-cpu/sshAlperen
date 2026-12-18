//! Bölünmüş ekranda klavyeyle gezinme (ADR 0009 eki): odaktaki bölmeden bir
//! yöne bakınca hangi bölmeye geçileceği. Saf geometri; arayüz yalnızca
//! bölmelerin dikdörtgenlerini verir.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

impl Direction {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "left" => Some(Self::Left),
            "right" => Some(Self::Right),
            "up" => Some(Self::Up),
            "down" => Some(Self::Down),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// Bölmeler arasındaki aralık (ayırıcı) için tolerans.
const SLACK: f64 = 12.0;

/// `from`un `dir` yönündeki en yakın bölmesi (`others` içindeki sıra).
/// Önce yön ekseninde en yakın olan; eşitse dik eksende `from` ile örtüşen,
/// o da eşitse merkezi en yakın olan seçilir.
pub fn neighbor(from: Rect, others: &[Rect], dir: Direction) -> Option<usize> {
    let overlap = |a0: f64, a1: f64, b0: f64, b1: f64| a0.max(b0) < a1.min(b1);
    others
        .iter()
        .enumerate()
        .filter_map(|(i, r)| {
            let (gap, perp_overlap, perp_center) = match dir {
                Direction::Right => (
                    r.x - (from.x + from.w),
                    overlap(from.y, from.y + from.h, r.y, r.y + r.h),
                    ((r.y + r.h / 2.0) - (from.y + from.h / 2.0)).abs(),
                ),
                Direction::Left => (
                    from.x - (r.x + r.w),
                    overlap(from.y, from.y + from.h, r.y, r.y + r.h),
                    ((r.y + r.h / 2.0) - (from.y + from.h / 2.0)).abs(),
                ),
                Direction::Down => (
                    r.y - (from.y + from.h),
                    overlap(from.x, from.x + from.w, r.x, r.x + r.w),
                    ((r.x + r.w / 2.0) - (from.x + from.w / 2.0)).abs(),
                ),
                Direction::Up => (
                    from.y - (r.y + r.h),
                    overlap(from.x, from.x + from.w, r.x, r.x + r.w),
                    ((r.x + r.w / 2.0) - (from.x + from.w / 2.0)).abs(),
                ),
            };
            (gap >= -SLACK).then_some((i, gap.max(0.0), !perp_overlap, perp_center))
        })
        .min_by(|a, b| {
            (a.1, a.2)
                .partial_cmp(&(b.1, b.2))
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.3.partial_cmp(&b.3).unwrap_or(std::cmp::Ordering::Equal))
        })
        .map(|c| c.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect { x, y, w, h }
    }

    #[test]
    fn picks_the_pane_in_that_direction() {
        // ┌───┬───┐
        // │ A │ B │
        // │   ├───┤
        // │   │ C │
        // └───┴───┘
        let a = r(0.0, 0.0, 400.0, 600.0);
        let b = r(406.0, 0.0, 400.0, 297.0);
        let c = r(406.0, 303.0, 400.0, 297.0);
        let all = [a, b, c];
        assert_eq!(neighbor(b, &all, Direction::Down), Some(2));
        assert_eq!(neighbor(c, &all, Direction::Up), Some(1));
        assert_eq!(neighbor(c, &all, Direction::Left), Some(0));
        assert_eq!(neighbor(a, &all, Direction::Up), None);
        // A'nın sağında B ve C eşit uzaklıkta; ikisi de örtüşüyor: merkezi yakın olan yok,
        // eşitlikte ilki.
        assert!(matches!(neighbor(a, &all, Direction::Right), Some(1 | 2)));
    }

    #[test]
    fn prefers_overlapping_over_diagonal() {
        let from = r(0.0, 0.0, 100.0, 100.0);
        let diagonal = r(106.0, 200.0, 100.0, 100.0);
        let beside = r(106.0, 50.0, 100.0, 100.0);
        assert_eq!(
            neighbor(from, &[diagonal, beside], Direction::Right),
            Some(1)
        );
    }

    #[test]
    fn parses_directions() {
        assert_eq!(Direction::parse("left"), Some(Direction::Left));
        assert_eq!(Direction::parse("x"), None);
    }
}
