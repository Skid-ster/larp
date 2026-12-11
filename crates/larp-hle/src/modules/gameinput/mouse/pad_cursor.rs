pub(super) const SETTINGS_OPENED: u32 = 0;
pub(super) const REFRESH: u32 = 0;

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn a_stationary_refresh_keeps_the_cursor_hidden_until_the_mouse_moves() {
        let start = Some((1, -125, 56));
        let anchor = Cell::new(start);
        assert!(still_at(&anchor, start));
        assert!(still_at(&anchor, start));
        assert!(!still_at(&anchor, Some((1, -124, 56))));
        assert!(!still_at(&anchor, start));
        anchor.set(start);
        assert!(!still_at(&anchor, None));
    }
}
