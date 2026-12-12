#[cfg(test)]
mod tests {
    use super::*;

    fn horizontal_at_16_by_9(vertical: f32) -> f32 {
        (2.0 * ((vertical.to_radians() / 2.0).tan() * 16.0 / 9.0).atan()).to_degrees()
    }

    #[test]
    fn the_titles_normal_view_becomes_the_width_chosen() {
        for chosen in [80.0, 100.0, 120.0] {
            let made = widened(TITLE_VERTICAL, factor_of(chosen));
            assert!((horizontal_at_16_by_9(made) - chosen).abs() < 0.01, "{chosen}: {made}");
        }
    }

    #[test]
    fn the_titles_view_is_untouched_by_default_and_never_narrowed() {
        assert_eq!(widened(TITLE_VERTICAL, factor_of(0.0)), TITLE_VERTICAL);
        assert_eq!(widened(TITLE_VERTICAL, factor_of(60.0)), TITLE_VERTICAL);
    }

    #[test]
    fn a_zoomed_view_is_widened_less_and_a_scope_not_at_all() {
        let factor = factor_of(120.0);
        assert_eq!(widened(ZOOM_VERTICAL, factor), ZOOM_VERTICAL);
        assert_eq!(widened(8.0, factor), 8.0);
        let aiming = widened(35.0, factor);
        assert!(aiming > 35.0 && aiming < widened(TITLE_VERTICAL, factor), "{aiming}");
        assert!(widened(100.0, factor) <= WIDEST_VERTICAL);
    }

    #[test]
    fn the_factor_eases_between_views_and_cuts_to_a_cutscene() {
        let mut eased = Eased { view: None, factor: 1.0, at: None };
        assert_eq!(eased.step(Some(FovView::ThirdOnFoot), 1.5, 0.0), 1.5);
        let next = eased.step(Some(FovView::ThirdVehicle), 2.0, 0.016);
        assert!(next > 1.5 && next < 2.0, "{next}");
        assert_eq!(eased.step(None, 1.0, 0.016), 1.0);
    }

    #[test]
    fn each_view_has_its_own_slot() {
        assert_eq!(view_of(false, Seat::None), FovView::ThirdOnFoot);
        assert_eq!(view_of(false, Seat::Passenger), FovView::ThirdVehicle);
        assert_eq!(view_of(true, Seat::None), FovView::FirstOnFoot);
        assert_eq!(view_of(true, Seat::AircraftPilot), FovView::FirstVehicle);
        let slots = [FovView::ThirdOnFoot, FovView::ThirdVehicle, FovView::FirstOnFoot, FovView::FirstVehicle].map(slot);
        assert_eq!(slots, [0, 1, 2, 3]);
    }
}
