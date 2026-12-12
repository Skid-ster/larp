#[cfg(test)]
mod tests {
    use super::*;
    use larp_game::settings::Page;
    use larp_gpu::hwinfo::Display;

    fn pc(gpu: &str, vendor: Vendor, vram_mb: u64) -> Hardware {
        Hardware {
            gpu: gpu.to_owned(),
            vendor,
            vram_mb,
            ram_gb: 32,
            threads: 16,
            os: Os::Windows11,
            display: Some(Display { width: 2560, height: 1440, refresh_hz: 144, hdr: false }),
        }
    }

    fn value<'a>(p: &'a Proposal, key: &str) -> Option<&'a str> {
        p.lines.iter().find(|l| l.key == key).map(|l| l.value)
    }

    fn nothing_set(_: Place, key: &str) -> String {
        if key == "console" { "series-x".to_owned() } else { String::new() }
    }

    #[test]
    fn cards_are_told_by_their_names() {
        let f = |name: &str, v| family(&pc(name, v, 8192));
        assert_eq!(f("NVIDIA GeForce RTX 2070 SUPER", Vendor::Nvidia), Family::Rtx20);
        assert_eq!(f("NVIDIA GeForce RTX 3060 Ti", Vendor::Nvidia), Family::Rtx30);
        assert_eq!(f("NVIDIA GeForce RTX 4060 Laptop GPU", Vendor::Nvidia), Family::Rtx40);
        assert_eq!(f("NVIDIA GeForce RTX 5070 Ti", Vendor::Nvidia), Family::Rtx50);
        assert_eq!(f("NVIDIA RTX 2000 Ada Generation", Vendor::Nvidia), Family::Rtx40);
        assert_eq!(f("NVIDIA RTX A2000", Vendor::Nvidia), Family::Rtx30);
        assert_eq!(f("NVIDIA GeForce GTX 1660 SUPER", Vendor::Nvidia), Family::NvidiaOld);
        assert_eq!(f("AMD Radeon RX 6700 XT", Vendor::Amd), Family::Rdna2);
        assert_eq!(f("AMD Radeon RX 7800 XT", Vendor::Amd), Family::Rdna3);
        assert_eq!(f("AMD Radeon RX 9070 XT", Vendor::Amd), Family::Rdna4);
        assert_eq!(f("AMD Radeon RX 5700 XT", Vendor::Amd), Family::AmdOther);
        assert_eq!(f("AMD Radeon RX 580 Series", Vendor::Amd), Family::AmdOther);
        assert_eq!(f("AMD Radeon(TM) Graphics", Vendor::Amd), Family::AmdOther);
        assert_eq!(f("Intel(R) Arc(TM) B580 Graphics", Vendor::Intel), Family::ArcB);
        assert_eq!(f("Intel(R) Arc(TM) A770 Graphics", Vendor::Intel), Family::ArcA);
        assert_eq!(f("Intel(R) UHD Graphics 770", Vendor::Intel), Family::IntelOther);
    }

    /// The memory a driver reports for a card of each nominal size.
    #[test]
    fn memory_tiers_take_what_drivers_report() {
        assert_eq!(tier(4096), Tier::Small);
        assert_eq!(tier(5980), Tier::Gb6);
        assert_eq!(tier(8031), Tier::Gb8);
        assert_eq!(tier(8192), Tier::Gb8);
        assert_eq!(tier(10053), Tier::Gb12);
        assert_eq!(tier(11264), Tier::Gb12);
        assert_eq!(tier(12282), Tier::Gb12);
        assert_eq!(tier(16200), Tier::Gb16);
        assert_eq!(tier(24576), Tier::Gb16);
    }

    /// The table's 8 GB row (docs/recommended-settings.md): Series S, DLSS or
    /// FSR balanced, textures one level down, the stream budget the layer's
    /// own, and frame generation left alone.
    #[test]
    fn an_8_gb_card_gets_the_tables_row() {
        for (name, vendor) in [("NVIDIA GeForce RTX 3070", Vendor::Nvidia), ("NVIDIA GeForce RTX 4060", Vendor::Nvidia), ("NVIDIA GeForce RTX 5060 Ti", Vendor::Nvidia), ("AMD Radeon RX 9060 XT", Vendor::Amd)] {
            let p = propose(&pc(name, vendor, 8192), None);
            assert_eq!(p.tier, Tier::Gb8, "{name}");
            assert_eq!(value(&p, "console"), Some("series-s"), "{name}");
            assert_eq!(value(&p, "upscaler_mode"), Some("balanced"), "{name}");
            assert_eq!(value(&p, "texture_detail"), Some("1 level down"), "{name}");
            assert_eq!(value(&p, "stream_budget"), Some("default"), "{name}");
            assert_eq!(value(&p, "frame_generation"), None, "{name}");
        }
    }

    #[test]
    fn a_6_gb_card_gets_series_s_and_the_coarsest_textures() {
        let p = propose(&pc("NVIDIA GeForce RTX 2060", Vendor::Nvidia, 6144), None);
        assert_eq!(value(&p, "console"), Some("series-s"));
        assert_eq!(value(&p, "texture_detail"), Some("2 levels down"));
        // The layer's default mode is performance already.
        assert_eq!(value(&p, "upscaler_mode"), None);
        assert_eq!(value(&p, "frame_generation"), None);
    }

    #[test]
    fn a_12_gb_card_gets_series_s_quality_and_1440p_on_a_1440p_display() {
        let p = propose(&pc("NVIDIA GeForce RTX 4070", Vendor::Nvidia, 12282), None);
        assert_eq!(value(&p, "console"), Some("series-s"));
        assert_eq!(value(&p, "upscaler_mode"), Some("quality"));
        assert_eq!(value(&p, "resolution"), Some("2560x1440"));
        assert_eq!(value(&p, "frame_generation"), Some("2x"));
        assert_eq!(value(&p, "texture_detail"), None);
        // A 1080p display, an ultrawide one and one not known: the size is left alone.
        for display in [Some(Display { width: 1920, height: 1080, refresh_hz: 60, hdr: false }), Some(Display { width: 3440, height: 1440, refresh_hz: 165, hdr: false }), None] {
            let mut hw = pc("NVIDIA GeForce RTX 4070", Vendor::Nvidia, 12282);
            hw.display = display;
            assert_eq!(value(&propose(&hw, None), "resolution"), None, "{display:?}");
        }
    }

    /// RTX 20 and 30 have no DLSS frame generation of their own: none is
    /// turned on, and the tools that add it are advice, never an action.
    #[test]
    fn rtx_30_gets_no_frame_generation_but_the_advice() {
        let p = propose(&pc("NVIDIA GeForce RTX 3080", Vendor::Nvidia, 10053), None);
        assert_eq!(value(&p, "frame_generation"), None);
        assert!(p.advice.contains(&Advice::ThirdPartyFrameGeneration));
        assert_eq!(value(&p, "console"), Some("series-s"));
        assert_eq!(value(&p, "upscaler_mode"), Some("quality"));
    }

    #[test]
    fn a_16_gb_card_keeps_its_console_and_gets_quality_with_frame_generation() {
        for (name, vendor) in [("NVIDIA GeForce RTX 4070 Ti SUPER", Vendor::Nvidia), ("AMD Radeon RX 7800 XT", Vendor::Amd), ("AMD Radeon RX 9070 XT", Vendor::Amd)] {
            let p = propose(&pc(name, vendor, 16200), None);
            assert_eq!(value(&p, "console"), None, "{name}");
            assert_eq!(value(&p, "upscaler_mode"), Some("quality"), "{name}");
            assert_eq!(value(&p, "frame_generation"), Some("2x"), "{name}");
            assert_eq!(value(&p, "resolution"), Some("2560x1440"), "{name}");
        }
    }

    /// Nothing known to harm is ever proposed: no stream budget or VRAM limit
    /// but the layer's own, and OptiScaler on Radeon only as a warning.
    #[test]
    fn nothing_harmful_is_proposed_for_any_card() {
        let cards = [
            ("NVIDIA GeForce RTX 2060", Vendor::Nvidia, 6144),
            ("NVIDIA GeForce RTX 3070", Vendor::Nvidia, 8192),
            ("NVIDIA GeForce RTX 3080", Vendor::Nvidia, 10053),
            ("NVIDIA GeForce RTX 4070", Vendor::Nvidia, 12282),
            ("NVIDIA GeForce RTX 5080", Vendor::Nvidia, 16200),
            ("AMD Radeon RX 6600", Vendor::Amd, 8176),
            ("AMD Radeon RX 6700 XT", Vendor::Amd, 12272),
            ("AMD Radeon RX 9070 XT", Vendor::Amd, 16300),
            ("Intel(R) Arc(TM) B580 Graphics", Vendor::Intel, 12216),
        ];
        for (name, vendor, vram) in cards {
            let p = propose(&pc(name, vendor, vram), Some(None));
            for l in &p.lines {
                if matches!(l.key, "stream_budget" | "card_budget") {
                    assert_eq!(l.value, "default", "{name}: {}", l.key);
                }
                assert_ne!((l.key, l.value), ("global_illumination_quality", "ultra"), "{name}");
            }
            assert_eq!(p.advice.contains(&Advice::OptiScalerOnAmd), vendor == Vendor::Amd, "{name}");
        }
    }

    /// Every line names an option of the F10 menu and one of its values.
    #[test]
    fn every_line_is_an_option_of_the_menu_with_one_of_its_values() {
        for (name, vendor, vram) in [
            ("NVIDIA GeForce RTX 2060", Vendor::Nvidia, 6144),
            ("NVIDIA GeForce RTX 4060", Vendor::Nvidia, 8192),
            ("NVIDIA GeForce RTX 4070", Vendor::Nvidia, 12282),
            ("NVIDIA GeForce RTX 4090", Vendor::Nvidia, 24576),
            ("AMD Radeon RX 9070 XT", Vendor::Amd, 16300),
        ] {
            for l in propose(&pc(name, vendor, vram), None).lines {
                match l.place {
                    Place::Settings => {
                        let def = SETTINGS.iter().find(|s| s.key == l.key).unwrap_or_else(|| panic!("{}: not an option", l.key));
                        assert!(crate::settings::parse(def, l.value).is_some(), "{} = {}: not a value", l.key, l.value);
                        // A line a player cannot see is a line too many.
                        assert!(matches!(def.page, Page::Picture | Page::Untested));
                    }
                    Place::Menu if l.key == "console" => assert!(matches!(l.value, "series-s" | "series-x")),
                    Place::Menu => {
                        let i = extra::start(l.key).unwrap_or_else(|| panic!("{}: not a start option", l.key));
                        let value = if l.value == "default" { "" } else { l.value };
                        assert!(extra::STARTS[i].values.iter().any(|(v, _)| *v == value), "{} = {}", l.key, l.value);
                    }
                }
                assert!(larp_core::i18n::lookup(l.why).is_some(), "{}: no text for {}", l.key, l.why);
                assert!(!l.evidence.is_empty());
            }
        }
    }

    /// Cards the release builds do not run on get advice and no settings.
    #[test]
    fn unsupported_cards_get_advice_and_no_settings() {
        for (name, vendor, vram, advice) in [
            ("NVIDIA GeForce GTX 1660 SUPER", Vendor::Nvidia, 6144, Advice::NoRayTracing),
            ("AMD Radeon RX 5700 XT", Vendor::Amd, 8176, Advice::NoRayTracing),
            ("Intel(R) Arc(TM) A770 Graphics", Vendor::Intel, 16256, Advice::ArcA),
            ("Intel(R) UHD Graphics 770", Vendor::Intel, 128, Advice::Integrated),
            ("AMD Radeon(TM) Graphics", Vendor::Amd, 512, Advice::Integrated),
            ("", Vendor::Other, 0, Advice::Integrated),
        ] {
            let p = propose(&pc(name, vendor, vram), None);
            assert!(p.lines.is_empty(), "{name}: {:?}", p.lines);
            assert!(p.advice.contains(&advice), "{name}: {:?}", p.advice);
        }
        let mut deck = pc("AMD Custom GPU 0405", Vendor::Amd, 1024);
        deck.os = Os::SteamDeck;
        let p = propose(&deck, None);
        assert!(p.lines.is_empty());
        assert_eq!(p.advice.first(), Some(&Advice::SteamDeck));
    }

    /// The shader heap is advice (it needs Administrator), by the card's
    /// memory, and only while the driver's default or less is set.
    #[test]
    fn the_shader_heap_is_advice_by_the_cards_memory() {
        let eight = pc("NVIDIA GeForce RTX 3070", Vendor::Nvidia, 8192);
        let twelve = pc("NVIDIA GeForce RTX 4070", Vendor::Nvidia, 12282);
        assert!(propose(&eight, Some(None)).advice.contains(&Advice::Heap(1024)));
        assert!(propose(&eight, Some(Some(512))).advice.contains(&Advice::Heap(1024)));
        assert!(propose(&twelve, Some(None)).advice.contains(&Advice::Heap(2048)));
        for read in [None, Some(Some(1024)), Some(Some(2048))] {
            assert!(!propose(&eight, read).advice.iter().any(|a| matches!(a, Advice::Heap(_))), "{read:?}");
        }
        let amd = pc("AMD Radeon RX 6600", Vendor::Amd, 8176);
        assert!(!propose(&amd, Some(None)).advice.iter().any(|a| matches!(a, Advice::Heap(_))));
    }

    #[test]
    fn little_memory_and_few_threads_are_advice() {
        let mut hw = pc("NVIDIA GeForce RTX 4060", Vendor::Nvidia, 8192);
        hw.ram_gb = 16;
        hw.threads = 8;
        let p = propose(&hw, None);
        assert!(p.advice.contains(&Advice::LowMemory) && p.advice.contains(&Advice::FewThreads));
        let p = propose(&pc("NVIDIA GeForce RTX 4060", Vendor::Nvidia, 8192), None);
        assert!(!p.advice.contains(&Advice::LowMemory) && !p.advice.contains(&Advice::FewThreads));
    }

    /// Only what differs is a change, and a guarded line only where its
    /// guard holds: a stream budget above the card's share, 4K on a small
    /// card, ultra global illumination on an RX 9000.
    #[test]
    fn changes_are_what_differs_and_guards_hold() {
        let p = propose(&pc("NVIDIA GeForce RTX 3070", Vendor::Nvidia, 8192), None);
        let keys = |list: &[Change]| list.iter().map(|c| c.line.key).collect::<Vec<_>>();
        assert_eq!(keys(&changes(&p, &nothing_set)), ["console", "upscaler_mode", "texture_detail"]);
        let set = |place: Place, key: &str| match (place, key) {
            (Place::Menu, "console") => "series-s".to_owned(),
            (_, "upscaler_mode") => "Balanced".to_owned(),
            (_, "texture_detail") => "1 level down".to_owned(),
            (_, "stream_budget") => "4000".to_owned(),
            (_, "resolution") => "3840x2160".to_owned(),
            _ => String::new(),
        };
        let list = changes(&p, &set);
        assert_eq!(keys(&list), ["resolution", "stream_budget"]);
        assert_eq!(list[1].from, "4000");
        // A 12 GB card keeps a budget under half its memory, loses one above.
        let p = propose(&pc("NVIDIA GeForce RTX 4070", Vendor::Nvidia, 12282), None);
        let with = |mb: &'static str| move |_: Place, key: &str| if key == "stream_budget" { mb.to_owned() } else { String::new() };
        assert!(!keys(&changes(&p, &with("4000"))).contains(&"stream_budget"));
        assert!(keys(&changes(&p, &with("7000"))).contains(&"stream_budget"));
        // Frame generation the player turned off stays off.
        let off = |_: Place, key: &str| if key == "frame_generation" { "off".to_owned() } else { String::new() };
        assert!(!keys(&changes(&p, &off)).contains(&"frame_generation"));
        assert!(keys(&changes(&p, &nothing_set)).contains(&"frame_generation"));
        let p = propose(&pc("AMD Radeon RX 9070 XT", Vendor::Amd, 16300), None);
        let ultra = |_: Place, key: &str| if key == "global_illumination_quality" { "ultra".to_owned() } else { String::new() };
        assert!(keys(&changes(&p, &ultra)).contains(&"global_illumination_quality"));
        assert!(!keys(&changes(&p, &nothing_set)).contains(&"global_illumination_quality"));
    }

    /// `larp recommend --apply`: the changes reach the two files, the other
    /// lines stay, a second run has nothing left to change, and the first
    /// start does not ask again.
    #[test]
    fn applying_to_the_files_writes_the_changes_and_keeps_the_rest() {
        let dir = std::env::temp_dir().join(format!("larp-recommend-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a scratch folder");
        let settings = dir.join("settings.ini");
        std::fs::write(&settings, "[picture]\nmotion_blur = off\nupscaler_mode = performance ; mine\n").expect("written");
        std::fs::write(dir.join("menu_style.ini"), "style = new\nstream_budget = 4000\n").expect("written");
        let p = propose(&pc("NVIDIA GeForce RTX 3070", Vendor::Nvidia, 8192), None);
        let list = changes(&p, &current_in_files(&settings));
        let n = apply_to_files(&settings, &list).expect("applied");
        let text = std::fs::read_to_string(&settings).unwrap_or_default();
        let menu = std::fs::read_to_string(dir.join("menu_style.ini")).unwrap_or_default();
        let again = changes(&p, &current_in_files(&settings));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(n, 4, "{list:?}");
        assert!(text.contains("motion_blur = off"), "{text}");
        assert!(text.contains("upscaler_mode = balanced ; mine"), "{text}");
        assert!(text.contains("texture_detail = 1 level down"), "{text}");
        assert!(menu.contains("console = series-s") && menu.contains("style = new"), "{menu}");
        assert!(!menu.contains("stream_budget"), "{menu}");
        assert!(menu.contains("recommend_prompt = done"), "{menu}");
        assert!(again.is_empty(), "{again:?}");
    }

    fn state_in(dir: &Path) -> State {
        State {
            path: dir.join("settings.ini"),
            file: file::File::parse(""),
            opts: SETTINGS
                .iter()
                .map(|def| crate::settings::Opt { def, wanted: None, running: None, queued: None, title: None, env: None })
                .collect(),
            menu: menu::Menu::default(),
            manager: None,
            live: false,
            applied: false,
        }
    }

    /// The question changes nothing by itself: the cursor starts on "Not
    /// now", Enter there and Escape leave every setting as it was, and only
    /// Apply writes. "Never ask" is remembered.
    #[test]
    fn nothing_changes_without_the_players_yes() {
        let dir = std::env::temp_dir().join(format!("larp-recommend-ask-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a scratch folder");
        // (An RTX 30: no line of its reaches the layer's own state at once.)
        let hw = pc("NVIDIA GeForce RTX 3080", Vendor::Nvidia, 10053);
        let p = propose(&hw, None);
        let mode = |s: &State| s.opts.iter().find(|o| o.def.key == "upscaler_mode").and_then(|o| o.wanted);
        let mut s = state_in(&dir);
        let r = review(&s, &hw, &p, true);
        assert_eq!(r.buttons(), [Button::Apply, Button::NotNow, Button::Never]);
        assert_eq!(r.buttons()[r.button], Button::NotNow);
        // Enter on the button the cursor starts on, then Escape: nothing set.
        for press in [CONFIRM, BACK] {
            s.menu.review = Some(review(&s, &hw, &p, true));
            act_on(&mut s, press);
            assert!(s.menu.review.is_none());
            assert_eq!(mode(&s), None);
            assert_eq!(menu::value(&s, PROMPT_KEY), None);
            assert!(!dir.join("settings.ini").exists());
        }
        // Right twice: Never ask.
        s.menu.review = Some(review(&s, &hw, &p, true));
        act_on(&mut s, RIGHT);
        act_on(&mut s, CONFIRM);
        assert_eq!(menu::value(&s, PROMPT_KEY).as_deref(), Some("never"));
        assert_eq!(mode(&s), None);
        // Left to Apply, Enter: applied, and written.
        s.menu.review = Some(review(&s, &hw, &p, false));
        act_on(&mut s, LEFT);
        act_on(&mut s, CONFIRM);
        let quality = SETTINGS.iter().find(|d| d.key == "upscaler_mode").and_then(|d| d.choices.iter().position(|c| c.text == "quality"));
        assert_eq!(mode(&s), quality);
        assert_eq!(menu::value(&s, PROMPT_KEY).as_deref(), Some("done"));
        let text = std::fs::read_to_string(dir.join("settings.ini")).unwrap_or_default();
        // Applied: nothing is left to change, and the review only closes.
        let after = review(&s, &hw, &p, false);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(text.contains("upscaler_mode = quality"), "{text}");
        assert!(after.changes.iter().all(|c| c.line.key == "console"), "{:?}", after.changes);
    }
}
