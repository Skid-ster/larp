#[cfg(test)]
mod tests {
    use super::*;

    const ERROR: &str = "converter shader.dxil v2: malformed shader: no DXIL part";

    #[test]
    fn the_list_is_sorted_and_of_whole_hashes() {
        assert!(NO_DXIL_PART.windows(2).all(|pair| pair[0] < pair[1]));
        for hash in NO_DXIL_PART {
            assert!(hash.len() == 16 && hash.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)), "{hash}");
        }
    }

    #[test]
    fn only_a_listed_compute_program_without_a_dxil_part_is_known() {
        for hash in NO_DXIL_PART {
            assert!(harmless("compute", hash, ERROR), "{hash}");
        }
        // A program that is not in the list keeps its warning, whatever its error.
        assert!(!harmless("compute", "0123456789abcdef", ERROR));
        // So does a listed one in another stage, or failing another way.
        assert!(!harmless("pixel", NO_DXIL_PART[0], ERROR));
        assert!(!harmless("compute", NO_DXIL_PART[0], "converter shader.dxil v2: unsupported instruction"));
        // The quad-mask variant's name is not a program's hash.
        assert!(!harmless("compute", "6a6c7b7fde59134f-quad-mask", ERROR));
    }

    #[test]
    fn the_summary_says_the_count_and_the_issue() {
        assert_eq!(
            summary(29),
            "shader: 29 of the title's 29 compute programs without a DXIL part did not translate, their pipelines' draws \
             are dropped (known, harmless, see #81)"
        );
    }
}
