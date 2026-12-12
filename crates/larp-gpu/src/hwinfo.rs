#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vendors_are_told_by_their_pci_id() {
        assert_eq!(Vendor::of(0x10DE), Vendor::Nvidia);
        assert_eq!(Vendor::of(0x1002), Vendor::Amd);
        assert_eq!(Vendor::of(0x8086), Vendor::Intel);
        assert_eq!(Vendor::of(0x1414), Vendor::Other);
    }

    /// Windows reports a little under the installed memory; the nearest GiB is
    /// what the player calls it.
    #[test]
    fn system_memory_rounds_to_the_installed_size() {
        assert_eq!(ram_gb_of(0), 0);
        assert_eq!(ram_gb_of(15_900 << 20), 16);
        assert_eq!(ram_gb_of(32_700 << 20), 32);
        assert_eq!(ram_gb_of(7_600 << 20), 7);
        assert_eq!(ram_gb_of(8_100 << 20), 8);
    }

    #[test]
    fn windows_11_starts_at_build_22000() {
        assert_eq!(windows_of(19045), Os::Windows10);
        assert_eq!(windows_of(22000), Os::Windows11);
        assert_eq!(windows_of(26100), Os::Windows11);
    }

    /// Reading this PC never fails and gives something a line can be made of.
    #[test]
    fn detection_does_not_fail() {
        let h = detect();
        assert!(h.threads >= 1);
        if !h.gpu.is_empty() {
            assert!(!h.gpu.contains('\0'));
        }
    }
}
