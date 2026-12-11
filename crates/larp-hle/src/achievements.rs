//! Achievement progress, recorded on this PC (#3188).
//!
//! Offline there is no service to take it, but before each progress update
//! for `achievements.xboxlive.com` the title asks for that request's token
//! (`XUserGetTokenAndSignatureAsync`, `modules::xuser`), which hands the
//! layer the request's method, URL and body. When the request is that
//! update, the numeric id and percentage of each achievement in the body are
//! kept, the highest per id, in `achievements.txt` beside the title's
//! `settings.ini`. Nothing else is read or kept: no names, no network, and
//! the token request still fails exactly as before.
//!
//! The data folder is per title (`<data>/<TITLE ID>/`, `apps/larp/src/run.rs`)
//! and a title reports its achievements under its one service config id, so
//! the achievement id alone is the key.
//!
//! The file is a line per achievement, `<id> <percent>` (tab-separated when
//! written), after a `#` comment. It is read once, kept in memory, and
//! rewritten whole (written beside, then renamed over) only when a
//! percentage goes up, which is a few times per session.

use std::collections::BTreeMap;
use std::path::Path;

/// The file's name, beside `settings.ini` (`runtime::Title::achievements_file`).
pub(crate) const FILE: &str = "achievements.txt";

/// The largest body read; the title's updates are under 200 bytes.
pub(crate) const MAX_BODY: usize = 64 << 10;

/// The most achievements kept; a title has tens of them.
const MAX_IDS: usize = 1024;

/// Progress by id, each percentage 0 to 100.
pub(crate) type Progress = BTreeMap<u32, u8>;

pub(crate) fn is_endpoint(_url: &str) -> bool {
    false
}

pub(crate) fn is_update(_method: &str, _url: &str) -> bool {
    false
}

pub(crate) fn parse_update(_body: &[u8]) -> Option<Progress> {
    None
}

pub(crate) fn parse_file(_text: &str) -> Option<(Progress, usize)> {
    None
}

pub(crate) fn format_file(_progress: &Progress) -> String {
    String::new()
}

pub(crate) fn merge(_kept: &mut Progress, _update: &Progress) -> Vec<(u32, u8)> {
    Vec::new()
}

pub(crate) fn read_file(_path: &Path) -> std::io::Result<Progress> {
    Ok(Progress::new())
}

pub(crate) fn write_file(_path: &Path, _progress: &Progress) -> std::io::Result<()> {
    Ok(())
}

pub(crate) fn noted_update(_body: &[u8]) {}

#[cfg(test)]
mod tests {
    use super::*;

    /// As the title sends it (the user and service ids changed).
    const URL: &str = "https://achievements.xboxlive.com/users/xuid(1234)/achievements/00000000-0000-0000-0000-000000000000/update";

    fn p(pairs: &[(u32, u8)]) -> Progress {
        pairs.iter().copied().collect()
    }

    #[test]
    fn only_post_to_the_update_endpoint() {
        assert!(is_update("POST", URL));
        assert!(is_update(
            "POST",
            &URL.replace(
                "https://achievements.xboxlive.com",
                "HTTPS://Achievements.XboxLive.com"
            )
        ));
        assert!(is_update("POST", &URL.replace(".com/", ".com:443/")));
        assert!(!is_update("GET", URL));
        assert!(!is_update("post", URL));
        assert!(!is_update("", URL));
        assert!(!is_update("POST", &format!("{URL}?x=1")));
        assert!(!is_update("POST", &format!("{URL}#x")));
        assert!(!is_update("POST", &URL.replace("/update", "/UPDATE")));
        assert!(!is_update("POST", &URL.replace("https", "http")));
        assert!(!is_update("POST", &URL.replace("/update", "/update/more")));
        assert!(!is_update("POST", &URL.replace("/update", "")));
        assert!(!is_update("POST", &URL.replace(".com/", ".com:8443/")));
        assert!(!is_update(
            "POST",
            &URL.replace(
                "achievements.xboxlive.com",
                "achievements.xboxlive.com.evil.example"
            )
        ));
        assert!(!is_update(
            "POST",
            "https://evil.example/achievements.xboxlive.com/users/x/achievements/y/update"
        ));
        assert!(!is_update(
            "POST",
            "https://userpresence.xboxlive.com/users/x/achievements/y/update"
        ));
        assert!(!is_update(
            "POST",
            "https://achievements.xboxlive.com/users//achievements/y/update"
        ));
        assert!(!is_update("POST", ""));
        assert!(!is_update("POST", "https:/"));
        assert!(!is_update("POST", "https://├⌐"));
    }

    #[test]
    fn the_title_body() {
        let body = br#"{"action":"progressUpdate","serviceConfigId":"00000000-0000-0000-0000-000000000000","titleId":1,"userId":"1234","achievements":[{"id":"3","percentComplete":100}]}"#;
        assert_eq!(parse_update(body), Some(p(&[(3, 100)])));
    }

    #[test]
    fn a_counted_terminator_is_dropped() {
        let body = b"{\"achievements\":[{\"id\":\"3\",\"percentComplete\":100}]}\0";
        assert_eq!(parse_update(body), Some(p(&[(3, 100)])));
    }

    #[test]
    fn spaces_numbers_order_and_several() {
        let body = b"{ \"achievements\" : [ { \"percentComplete\" : 40 , \"id\" : 12 },\n{\"id\":\"7\",\"percentComplete\":\"100\"} ] }";
        assert_eq!(parse_update(body), Some(p(&[(7, 100), (12, 40)])));
    }

    #[test]
    fn other_ids_and_nested_keys_are_not_achievements() {
        let body = br#"{"achievements":[{"userId":"9","titleId":5,"percentComplete":100}]}"#;
        assert_eq!(parse_update(body), Some(Progress::new()));
        let body = br#"{"x":{"achievements":[{"id":"1","percentComplete":100}]}}"#;
        assert_eq!(parse_update(body), None);
        let body = br#"{"note":"a } ] { \" \u00e9 achievements","achievements":[{"id":"1","x":{"id":"99","percentComplete":5},"s":"}{]","percentComplete":100},{"id":"2","percentComplete":50}]}"#;
        assert_eq!(parse_update(body), Some(p(&[(1, 100), (2, 50)])));
    }

    #[test]
    fn bad_items_are_skipped_and_percent_clamped() {
        let body = br#"{"achievements":[
            {"id":"x","percentComplete":100},{"id":"-1","percentComplete":100},
            {"id":"99999999999","percentComplete":100},{"id":"4"},{"id":"3 abc","percentComplete":100},
            {"id":"3,5","percentComplete":100},{"id":3.5,"percentComplete":100},{"id":"","percentComplete":100},
            {"id":"10","percentComplete":-5},{"id":"11","percentComplete":"50.5"},{"id":"12","percentComplete":true},
            {"id":"5","percentComplete":250},{"id":"6","percentComplete":99.9},{"id": 9 ,"percentComplete":1e2},
            {"id":"13","percentComplete":1e400},{"id":"14","percentComplete":100e-2},[1],"x",null
        ]}"#;
        assert_eq!(
            parse_update(body),
            Some(p(&[(5, 100), (6, 99), (9, 100), (14, 1)]))
        );
    }

    #[test]
    fn same_id_keeps_the_higher_percent() {
        let body = br#"{"achievements":[{"id":"8","percentComplete":100},{"id":"8","percentComplete":30}]}"#;
        assert_eq!(parse_update(body), Some(p(&[(8, 100)])));
    }

    #[test]
    fn malformed_and_oversized_bodies_are_refused() {
        for body in [
            &br#"{"achievements":[{"id":"1","percentComplete":100},{"id":"2","perc"#[..],
            br#"{"achievements":[{"id":"1","percentComplete":100}}"#,
            br#"{"achievements":[{"id":"1","percentComplete":100}]"#,
            br#"{"achievements":[{"id":"1","percentComplete":100}]} x"#,
            br#"{"achievements":[{"id":"1","percentComplete":100},]}"#,
            br#"{"achievements":[{"id":"1","percentComplete":01}]}"#,
            br#"{"achievements":[{"id":"1","percentComplete":100}],}"#,
            br#"{'achievements':[]}"#,
            br#"{"achievements":"[{\"id\":1}]"}"#,
            br#"{"other":[{"id":"1","percentComplete":100}]}"#,
            br#"[{"achievements":[]}]"#,
            b"{\"achievements\":[],\"s\":\"a\x01\"}",
            b"{\"achievements\":[],\"s\":\"\\x\"}",
            b"{\"achievements\":[],\"s\":\"\\u12\"}",
            b"{\"achievements\":[\xff]}",
            b"",
            b"{\"achievements\"",
        ] {
            assert_eq!(
                parse_update(body),
                None,
                "{}",
                String::from_utf8_lossy(body)
            );
        }
        assert_eq!(
            parse_update(br#"{"achievements":[]}"#),
            Some(Progress::new())
        );
        let deep = format!(
            r#"{{"achievements":[],"x":{}{}}}"#,
            "[".repeat(100),
            "]".repeat(100)
        );
        assert_eq!(parse_update(deep.as_bytes()), None);
        let mut big = br#"{"achievements":[{"id":"1","percentComplete":100}],"pad":""#.to_vec();
        big.resize(MAX_BODY, b' ');
        big.extend_from_slice(b"\"}");
        assert_eq!(parse_update(&big), None);
    }

    #[test]
    fn ids_are_bounded() {
        let items: Vec<String> = (0..MAX_IDS as u32 + 10)
            .map(|i| format!(r#"{{"id":{i},"percentComplete":1}}"#))
            .collect();
        let body = format!(r#"{{"achievements":[{}]}}"#, items.join(","));
        assert!(body.len() <= MAX_BODY);
        assert_eq!(
            parse_update(body.as_bytes()).map(|u| u.len()),
            Some(MAX_IDS)
        );
    }

    #[test]
    fn merge_keeps_the_maximum() {
        let mut kept = p(&[(1, 40), (2, 100)]);
        assert_eq!(merge(&mut kept, &p(&[(1, 30), (2, 50)])), vec![]);
        assert_eq!(kept, p(&[(1, 40), (2, 100)]));
        assert_eq!(
            merge(&mut kept, &p(&[(1, 100), (3, 0), (4, 7)])),
            vec![(1, 100), (3, 0), (4, 7)]
        );
        assert_eq!(kept, p(&[(1, 100), (2, 100), (3, 0), (4, 7)]));
    }

    #[test]
    fn file_round_trip_and_hand_edits() {
        let kept = p(&[(3, 100), (12, 40)]);
        let text = format_file(&kept);
        assert!(text.starts_with('#'));
        assert!(text.ends_with("3\t100\n12\t40\n"));
        assert_eq!(parse_file(&text), Some((kept, 0)));
        let edited = "\u{FEFF}# x\r\n3 50\r\n\njunk\n3\t90\n4\n5  300\n6\t-1\n7 1 2\n";
        assert_eq!(parse_file(edited), Some((p(&[(3, 90), (5, 100)]), 4)));
        assert_eq!(parse_file(""), Some((Progress::new(), 0)));
        assert_eq!(parse_file("# only a note\n\n"), Some((Progress::new(), 0)));
        assert_eq!(parse_file("junk\nmore junk\n"), None);
    }

    fn temp_dir(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "larp-achievements-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ))
    }

    #[test]
    fn file_write_and_read() {
        let dir = temp_dir("rw");
        let path = dir.join("sub").join(FILE);
        assert_eq!(read_file(&path).unwrap(), Progress::new());
        write_file(&path, &p(&[(1, 40)])).unwrap();
        write_file(&path, &p(&[(1, 100), (2, 5)])).unwrap();
        assert_eq!(read_file(&path).unwrap(), p(&[(1, 100), (2, 5)]));
        let leftovers = std::fs::read_dir(path.parent().unwrap()).unwrap().count();
        assert_eq!(leftovers, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_utf16_file_is_read_and_a_garbled_one_refused() {
        let dir = temp_dir("utf16");
        let path = dir.join(FILE);
        std::fs::create_dir_all(&dir).unwrap();
        let mut bytes = vec![0xFF, 0xFE];
        bytes.extend("3\t100\r\n".encode_utf16().flat_map(u16::to_le_bytes));
        std::fs::write(&path, &bytes).unwrap();
        assert_eq!(read_file(&path).unwrap(), p(&[(3, 100)]));
        std::fs::write(&path, b"\x00\x01garbage\n").unwrap();
        assert!(read_file(&path).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
