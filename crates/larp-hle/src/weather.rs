#[cfg(test)]
mod tests {
    use super::*;

    fn mk_clock(year: i32, month: i32, day: i32, hour: i32, minute: i32) -> Clock {
        Clock { weekday: 0, day, month, year, hour, minute, second: 0, ms: 0 }
    }

    /// A flag table of `capacity` slots with `keys` put where the title
    /// probes for them.
    fn flag_table(capacity: u32, keys: &[u32]) -> Vec<u8> {
        let mut table = vec![0u8; capacity as usize * FLAG_BYTES];
        for &key in keys {
            let mut slot = key & (capacity - 1);
            while u32_at(&table, slot as usize * FLAG_BYTES) != 0 {
                slot = (slot + 1) & (capacity - 1);
            }
            table[slot as usize * FLAG_BYTES..][..4].copy_from_slice(&key.to_le_bytes());
        }
        table
    }

    /// Memory for the tests: blocks by address; a read outside one fails,
    /// as the kernel's does.
    struct Memory(Vec<(usize, Vec<u8>)>);

    impl Memory {
        fn read(&self, addr: usize, out: &mut [u8]) -> bool {
            self.0.iter().any(|(at, bytes)| {
                let Some(from) = addr.checked_sub(*at) else { return false };
                let Some(src) = bytes.get(from..from + out.len()) else { return false };
                out.copy_from_slice(src);
                true
            })
        }
    }

    const SETS_AT: usize = 0x1000;

    /// The title's sets as loaded: every season with two cycles, the
    /// chapters' cycles where [`STORY`] has them, at `SETS_AT`.
    fn title_sets() -> Memory {
        let cycles: [[u32; 2]; SEASONS] =
            [[0x1111_0000, 0xd74c_17e3], [0x011c_fbc6, 0x6f9d_6d8a], [0xe402_eeea, 0x2222_0001], [0xb0f3_4e0c, 0x3333_0001]];
        let mut sets = vec![0u8; SEASONS * SET_BYTES];
        let mut blocks = Vec::new();
        for s in 0..SEASONS {
            let at = 0x2000 + s * 0x100;
            let set = &mut sets[s * SET_BYTES..][..SET_BYTES];
            set[..4].copy_from_slice(&SEASON_HASHES[s].to_le_bytes());
            set[8..16].copy_from_slice(&(at as u64).to_le_bytes());
            set[0x10..0x12].copy_from_slice(&2u16.to_le_bytes());
            let mut block = vec![0u8; 2 * CYCLE_BYTES];
            for (i, hash) in cycles[s].iter().enumerate() {
                block[i * CYCLE_BYTES..][..4].copy_from_slice(&hash.to_le_bytes());
            }
            blocks.push((at, block));
        }
        blocks.push((SETS_AT, sets));
        Memory(blocks)
    }

    fn seasons() -> Seasons {
        let memory = title_sets();
        Seasons::read(SETS_AT, 4, &|a, o| memory.read(a, o)).expect("the title's sets")
    }

    #[test]
    fn a_flag_is_found_where_the_title_probes_for_it() {
        // 0x0161_2dbb & 15 = 11; its slot taken, it is one further on.
        let table = flag_table(16, &[0x1000_000b, 0x0161_2dbb]);
        assert_eq!(u32_at(&table, 12 * FLAG_BYTES), 0x0161_2dbb);
        assert!(flag_set(&table, 16, 0x0161_2dbb));
        assert!(flag_set(&table, 16, 0x1000_000b));
        assert!(!flag_set(&table, 16, 0x9817_5b29));
        // A full table without the flag ends the probe.
        let full = flag_table(4, &[1, 2, 3, 4]);
        assert!(!flag_set(&full, 4, 0x9817_5b29));
    }

    #[test]
    fn the_furthest_chapter_whose_flag_is_set_is_the_step() {
        let table = flag_table(512, &[0x0161_2dbb, 0x63f7_f2eb, 0x47b0_3a5c, 0xdead_beef]);
        let memory = Memory(vec![(0x5000, table)]);
        let read = |a: usize, o: &mut [u8]| memory.read(a, o);
        let mut buf = Vec::new();
        // Summer is the furthest of the three set.
        assert_eq!(story_step(512, 4, 0x5000, &mut buf, &read), Ok(1));
        // No table yet: no chapter, the title's weather as it is.
        assert_eq!(story_step(0, 0, 0, &mut buf, &read), Ok(STORY.len()));
        assert_eq!(story_step(512, 0, 0, &mut buf, &read), Ok(STORY.len()));
    }

    #[test]
    fn a_flag_table_that_is_not_one_is_not_read() {
        let memory = Memory(vec![(0x5000, flag_table(512, &[0x9817_5b29]))]);
        let reads = std::cell::Cell::new(0);
        let read = |a: usize, o: &mut [u8]| {
            reads.set(reads.get() + 1);
            memory.read(a, o)
        };
        let mut buf = Vec::new();
        // An oversized capacity, one that is no power of two, more used than there is room for.
        assert_eq!(story_step(MAX_FLAG_SLOTS * 2, 4, 0x5000, &mut buf, &read), Err(Skip::NotNow));
        assert_eq!(story_step(u32::MAX, 4, 0x5000, &mut buf, &read), Err(Skip::NotNow));
        assert_eq!(story_step(500, 4, 0x5000, &mut buf, &read), Err(Skip::NotNow));
        assert_eq!(story_step(512, 513, 0x5000, &mut buf, &read), Err(Skip::NotNow));
        assert_eq!(reads.get(), 0, "nothing is read by a header that is not a table's");
        // The capacity says more than is mapped: the copy fails, nothing is decided.
        assert_eq!(story_step(1024, 4, 0x5000, &mut buf, &read), Err(Skip::NotNow));
        // Freed since: the same.
        assert_eq!(story_step(512, 4, 0x9000, &mut buf, &read), Err(Skip::NotNow));
        assert_eq!(story_step(512, 4, 0x5000, &mut buf, &read), Ok(0));
    }

    #[test]
    fn the_season_sets_are_read_as_the_title_has_them() {
        let s = seasons();
        assert_eq!(s.find(0x3eac_282a, 0xd74c_17e3), Some([0, 1]));
        assert_eq!(s.find(0x6c51_f409, 0xb0f3_4e0c), Some([3, 0]));
        assert_eq!(s.find(0x6c51_f409, 0xd74c_17e3), None);
        // Every chapter's season is in them, and each is later than the one before.
        let ranks: Vec<usize> =
            STORY.iter().map(|c| s.rank(s.find(c.1, c.2).expect("a chapter's season")).unwrap()).collect();
        assert!(ranks.windows(2).all(|w| w[0] > w[1]), "{ranks:?}");
    }

    #[test]
    fn season_sets_that_are_not_the_titles_leave_it_alone() {
        let good = title_sets();
        let read_good = |a: usize, o: &mut [u8]| good.read(a, o);
        // Not loaded yet.
        assert_eq!(Seasons::read(0, 4, &read_good), Err(Skip::NotNow));
        assert_eq!(Seasons::read(SETS_AT, 0, &read_good), Err(Skip::NotNow));
        // Another number of sets.
        assert!(matches!(Seasons::read(SETS_AT, 5, &read_good), Err(Skip::Differs(_))));
        // The sets' pointer reaches nothing.
        assert_eq!(Seasons::read(0x7000, 4, &read_good), Err(Skip::NotNow));

        let patched = |at: usize, bytes: &[u8]| {
            let mut m = title_sets();
            let sets = &mut m.0.iter_mut().find(|(a, _)| *a == SETS_AT).unwrap().1;
            sets[at..at + bytes.len()].copy_from_slice(bytes);
            Seasons::read(SETS_AT, 4, &|a, o| m.read(a, o))
        };
        // A set that is no season; a cycle count of none, and of too many.
        assert!(matches!(patched(SET_BYTES, &0xdead_beef_u32.to_le_bytes()), Err(Skip::Differs(_))));
        assert!(matches!(patched(0x10, &0u16.to_le_bytes()), Err(Skip::Differs(_))));
        assert!(matches!(patched(0x10, &9u16.to_le_bytes()), Err(Skip::Differs(_))));
        // A cycles pointer that is null, and one that reaches nothing.
        assert_eq!(patched(8, &0u64.to_le_bytes()), Err(Skip::NotNow));
        assert_eq!(patched(8, &0x7000_u64.to_le_bytes()), Err(Skip::NotNow));
        // More cycles than are mapped (8 of 40 bytes in a block of 80).
        assert_eq!(patched(0x10, &8u16.to_le_bytes()), Err(Skip::NotNow));
    }

    #[test]
    fn the_season_only_goes_forward() {
        let s = seasons();
        // Summer's chapter (step 1) from the winter the title loads with.
        assert_eq!(s.ahead(1, [0, 0]), Ok(Some([2, 0])));
        // Already there, or further on (autumn; summer's second cycle): left.
        assert_eq!(s.ahead(1, [2, 0]), Ok(None));
        assert_eq!(s.ahead(1, [3, 0]), Ok(None));
        assert_eq!(s.ahead(1, [2, 1]), Ok(None));
        // No chapter yet.
        assert_eq!(s.ahead(STORY.len(), [0, 0]), Ok(None));
        // The first chapter's winter is the second cycle of the first set.
        assert_eq!(s.ahead(4, [0, 0]), Ok(Some([0, 1])));
        // An active index at its count's boundary, or past it: nothing is decided.
        assert_eq!(s.ahead(1, [0, 2]), Err(Skip::NotNow));
        assert_eq!(s.ahead(1, [4, 0]), Err(Skip::NotNow));
        assert!(s.has([3, 1]) && !s.has([3, 2]) && !s.has([4, 0]));
    }

    #[test]
    fn a_script_s_season_is_left_until_a_load_or_a_new_chapter() {
        let mut s = Session::new();
        let c0 = mk_clock(2026, 0, 10, 12, 0);
        // First sight: the chapter's summer (set 2, cycle 0) is asked for.
        let d = s.decide(&c0, [0, 0], Some([2, 0]), 1, -1, false, false, 0);
        assert_eq!(d, Decision { release_pin: None, set_season: Some(([2, 0], "summer, cycle 0")) });
        // As `look` does once the title took it.
        s.pending = false;
        s.written = [2, 0];
        s.last_active = [2, 0];

        // A script switches to another season on purpose: left alone.
        let c1 = mk_clock(2026, 0, 10, 12, 5);
        assert_eq!(s.decide(&c1, [1, 0], Some([2, 0]), 1, -1, false, false, 0).set_season, None);
        let c2 = mk_clock(2026, 0, 10, 12, 10);
        assert_eq!(s.decide(&c2, [1, 0], Some([2, 0]), 1, -1, false, false, 0).set_season, None);

        // After a load or a time skip (more than 15 minutes): asked for again.
        let c3 = mk_clock(2026, 0, 10, 14, 0);
        assert_eq!(s.decide(&c3, [1, 0], Some([2, 0]), 1, -1, false, false, 0).set_season, Some(([2, 0], "summer, cycle 0")));
        // And at a new chapter.
        s.pending = false;
        let c4 = mk_clock(2026, 0, 10, 14, 5);
        assert_eq!(s.decide(&c4, [2, 0], Some([3, 0]), 0, -1, false, false, 0).set_season, Some(([3, 0], "autumn, cycle 0")));
    }

    #[test]
    fn nothing_is_asked_while_a_script_holds_the_weather() {
        let mut s = Session::new();
        let c0 = mk_clock(2026, 0, 10, 12, 0);
        // A forced type, then a timed transition or hold: the season waits.
        assert_eq!(s.decide(&c0, [0, 0], Some([2, 0]), 1, 3, false, false, 0), Decision { release_pin: None, set_season: None });
        let c1 = mk_clock(2026, 0, 10, 12, 3);
        assert_eq!(s.decide(&c1, [0, 0], Some([2, 0]), 1, -1, true, false, 0), Decision { release_pin: None, set_season: None });
        // Frozen by a script: the season waits too.
        let c2 = mk_clock(2026, 0, 10, 12, 5);
        assert_eq!(s.decide(&c2, [0, 0], Some([2, 0]), 1, -1, false, true, 0), Decision { release_pin: None, set_season: None });
        // Let go of: asked for now.
        let c2 = mk_clock(2026, 0, 10, 12, 6);
        assert_eq!(s.decide(&c2, [0, 0], Some([2, 0]), 1, -1, false, false, 0).set_season, Some(([2, 0], "summer, cycle 0")));
    }

    #[test]
    fn a_forced_weather_is_let_go_after_a_save_or_a_whole_day_but_not_while_held() {
        let mut s = Session::new();
        // A forced type 3, no save since the start.
        let c0 = mk_clock(2026, 0, 10, 10, 0);
        assert_eq!(s.decide(&c0, [0, 0], None, STORY.len(), 3, false, false, 0).release_pin, None);
        // The title saves at 10:05 with it still on: ten minutes are waited.
        let c1 = mk_clock(2026, 0, 10, 10, 5);
        assert_eq!(s.decide(&c1, [0, 0], None, STORY.len(), 3, false, false, 1).release_pin, None);
        let c2 = mk_clock(2026, 0, 10, 10, 14);
        assert_eq!(s.decide(&c2, [0, 0], None, STORY.len(), 3, false, false, 1).release_pin, None);
        // A timed transition or hold running: neither let go of nor a season asked.
        let mut held = Session::new();
        held.decide(&c0, [0, 0], None, STORY.len(), 3, false, false, 0);
        held.decide(&c1, [0, 0], None, STORY.len(), 3, false, false, 1);
        let d = held.decide(&mk_clock(2026, 0, 10, 10, 15), [0, 0], Some([2, 0]), 1, 3, true, false, 1);
        assert_eq!(d, Decision { release_pin: None, set_season: None });
        // Still on at 10:15: let go of.
        let c3 = mk_clock(2026, 0, 10, 10, 15);
        assert_eq!(s.decide(&c3, [0, 0], None, STORY.len(), 3, false, false, 1).release_pin, Some("still on after a save"));

        // With no save, a forced type on through a whole in-game day.
        let mut t = mk_clock(2026, 0, 11, 0, 0);
        assert_eq!(s.decide(&t, [0, 0], None, STORY.len(), 5, false, false, 1).release_pin, None);
        let mut released = None;
        for step in 1..=145 {
            t.hour = (step * 10) / 60 % 24;
            t.minute = (step * 10) % 60;
            t.day = 11 + (step * 10) / 1440;
            if let Some(why) = s.decide(&t, [0, 0], None, STORY.len(), 5, false, false, 1).release_pin {
                released = Some((step, why));
                break;
            }
        }
        assert_eq!(released, Some((144, "on for a whole in-game day")));
    }

    #[test]
    fn a_save_before_the_weather_was_forced_or_before_a_load_does_not_count() {
        let mut s = Session::new();
        let c0 = mk_clock(2026, 0, 10, 10, 0);
        s.decide(&c0, [0, 0], None, STORY.len(), -1, false, false, 0);
        // A save with nothing forced, then a mission forces a type.
        let c1 = mk_clock(2026, 0, 10, 10, 5);
        s.decide(&c1, [0, 0], None, STORY.len(), -1, false, false, 1);
        let c2 = mk_clock(2026, 0, 10, 10, 10);
        assert_eq!(s.decide(&c2, [0, 0], None, STORY.len(), 7, false, false, 1).release_pin, None);
        let c3 = mk_clock(2026, 0, 10, 10, 25);
        assert_eq!(s.decide(&c3, [0, 0], None, STORY.len(), 7, false, false, 1).release_pin, None);
        // Another type forced: the day is counted from there.
        let c4 = mk_clock(2026, 0, 10, 10, 30);
        assert_eq!(s.decide(&c4, [0, 0], None, STORY.len(), 8, false, false, 1).release_pin, None);
    }

    #[test]
    fn only_the_games_save_slots_count_as_saves() {
        let before = SAVES.load(Relaxed);
        saved("Player");
        saved("SettingsProfileSettings");
        assert_eq!(SAVES.load(Relaxed), before);
        saved("SARC0004");
        assert_eq!(SAVES.load(Relaxed), before + 1);
    }

    #[test]
    fn other_bytes_are_left_alone() {
        // Zeroes where the title's code would be: the first check fails.
        let image = vec![0u8; 0x4c4_0000];
        // SAFETY: the vector's bytes.
        unsafe {
            assert!(checks(image.as_ptr() as usize, image.len()).is_err());
            // An image too small to hold the code is not read past its end.
            assert!(checks(image.as_ptr() as usize, 16).is_err());
        }
        // Another build: nothing read, nothing placed, and said so. Off: the same.
        // SAFETY: nothing is read for another build's hash, or with the option off.
        unsafe {
            assert_eq!(place(true, "00", 0, 0), PLACED_OTHER_BUILD);
            assert_eq!(place(false, RETAIL_BUILD, 0, 0), PLACED_NOT_ASKED);
            // The retail build's hash over other bytes: the checks say no.
            assert_eq!(place(true, RETAIL_BUILD, image.as_ptr() as usize, image.len()), PLACED_DIFFERS);
        }
        assert_eq!(BASE.load(Relaxed), 0);
        assert_eq!(status_of(PLACED_OTHER_BUILD, true), "not for this game build (1.0.2.1 only)");
        assert_eq!(status_of(PLACED_NOT_ASKED, true), "on from the next start");
        assert_eq!(status_of(PLACED_NOT_ASKED, false), "");
        assert_eq!(status_of(PLACED_YES, true), "active");
    }

    /// A stale table fails here, not at install: the sites are distinct,
    /// each displacement lies inside its instruction after its first
    /// bytes, and what is hooked and called is what the uses reach.
    #[test]
    fn the_checked_sites_are_consistent() {
        let mut sites: Vec<usize> = USES.iter().chain([&UNLOCK_JUMP]).map(|u| u.0).collect();
        for &(at, len, disp, op, want, what) in USES.iter().chain([&UNLOCK_JUMP]) {
            assert!(disp >= op.len() && disp + 4 <= len, "{what}");
            assert!(at != 0 && want != 0, "{what}");
        }
        sites.sort_unstable();
        sites.dedup();
        assert_eq!(sites.len(), USES.len() + 1, "two uses at one place");
        let reached = |target: usize| USES.iter().any(|u| u.4 == target);
        for global in [
            OVER_TYPE, HOLD_UNTIL, FORCED_TYPE, FROZEN, TRANSITION_FROM, SETS, SET_COUNT, ACTIVE_SET, ACTIVE_CYCLE,
            CLOCK, FLAGS_CAPACITY, FLAGS_USED, FLAGS_ENTRIES, WEATHER_LOCK, LOCK, HOLD_EXPIRED, SET_CYCLE_BY_HASH,
        ] {
            assert!(reached(global), "title+{global:#x} is used unchecked");
        }
        assert_eq!(UNLOCK_JUMP.4, UNLOCK);
        assert!(ENTRIES.iter().any(|e| e.0 == CLEAR_FORCED) && ENTRIES.iter().any(|e| e.0 == WEATHER_UPDATE));
        // The release's two writes are inside the function whose first bytes are checked.
        assert!((CLEAR_FORCED..CLEAR_FORCED + 0x30).contains(&0x237_0e80));
        assert!((CLEAR_FORCED..CLEAR_FORCED + 0x30).contains(&0x237_0e8f));
        // The chapters' flags and cycles differ.
        for (i, a) in STORY.iter().enumerate() {
            assert!(SEASON_HASHES.contains(&a.1));
            for b in &STORY[i + 1..] {
                assert_ne!(a.0, b.0);
                assert_ne!(a.2, b.2);
            }
        }
    }

    #[test]
    fn the_default_is_the_one_the_settings_name() {
        let named = larp_game::settings::Target::WeatherFix.layer_default();
        assert_eq!(named, Some(if DEFAULT_ON { "on" } else { "off" }));
    }

    #[test]
    fn the_clock_is_checked_before_it_is_used() {
        assert!(clock_valid(&mk_clock(2026, 5, 15, 12, 30)));
        assert!(!clock_valid(&mk_clock(0, 0, 0, 0, 0)));
        assert!(!clock_valid(&mk_clock(2026, 12, 1, 0, 0)));
        assert!(clock_minutes(&mk_clock(2026, 0, 31, 23, 59)) < clock_minutes(&mk_clock(2026, 1, 1, 0, 0)));
    }
}
