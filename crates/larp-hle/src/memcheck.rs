#[cfg(all(test, target_arch = "x86_64"))]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Memory::{
        MEM_DECOMMIT, MEM_RELEASE, MEM_RESERVE, VirtualAlloc, VirtualFree, VirtualProtect,
    };

    /// The tests that allocate and free pages run one at a time (a freed
    /// address could be another test's next allocation).
    static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn advisory_readable(at: usize, len: usize) -> bool {
        // SAFETY: the answer is only compared, nothing is read raw.
        unsafe { readable(at, len) }
    }

    /// The tests read and write only buffers and pages they own (the
    /// buffers initialized), and nothing reads or writes them through a
    /// reference during the copy.
    fn get<T: Plain>(at: usize) -> Option<T> {
        // SAFETY: as above.
        unsafe { read(at) }
    }

    fn get_bytes(at: usize, buf: &mut [u8]) -> bool {
        // SAFETY: as above.
        unsafe { read_bytes(at, buf) }
    }

    fn put<T: Plain>(at: usize, value: T) -> bool {
        // SAFETY: as above.
        unsafe { write(at, value) }
    }

    fn put_bytes(at: usize, bytes: &[u8]) -> bool {
        // SAFETY: as above.
        unsafe { write_bytes(at, bytes) }
    }

    fn advisory_writable(at: usize, len: usize) -> bool {
        // SAFETY: the answer is only compared, nothing is written raw.
        unsafe { writable(at, len) }
    }

    #[test]
    fn own_memory_reads_and_writes() {
        let mut data = vec![0x11u8, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88];
        let at = data.as_mut_ptr() as usize;
        assert!(advisory_readable(at, data.len()));
        assert!(advisory_writable(at, data.len()));
        assert_eq!(get::<u32>(at), Some(0x4433_2211));
        // Asked twice: the second is a kept answer.
        assert_eq!(get::<u32>(at + 4), Some(0x8877_6655));
        let mut buf = [0u8; 8];
        assert!(get_bytes(at, &mut buf));
        assert_eq!(buf, [0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88]);
        assert_eq!(
            get::<[u8; 8]>(at),
            Some([0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88])
        );
        assert_eq!(get::<[u16; 2]>(at), Some([0x2211, 0x4433]));
        assert!(put::<u16>(at + 2, 0xbeef));
        assert!(put_bytes(at + 6, &[0x99]));
        assert_eq!(data, [0x11, 0x22, 0xef, 0xbe, 0x55, 0x66, 0x99, 0x88]);
    }

    #[test]
    fn low_and_wrapping_addresses_refused() {
        assert!(!advisory_readable(0, 4));
        assert!(!advisory_readable(0x1000, 4));
        assert!(!advisory_readable(usize::MAX - 2, 8));
        assert_eq!(get::<u64>(0x10), None);
        assert!(!put::<u64>(0x10, 1));
        assert!(!put_bytes(usize::MAX - 2, &[0; 8]));
    }

    #[test]
    fn reserved_memory_refused_and_a_faulting_copy_survives() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: a fresh reservation of ours (it stays ours to the end, so
        // no other test gets these addresses).
        let base = unsafe { VirtualAlloc(std::ptr::null(), 0x20000, MEM_RESERVE, PAGE_READWRITE) } as usize;
        assert_ne!(base, 0);
        assert!(!advisory_readable(base, 4));
        assert_eq!(get::<u32>(base), None);
        assert!(!put::<u32>(base, 1));
        // Commit the first page, read it (kept), then decommit it: the kept
        // answer is used and the copies fail instead of crashing.
        // SAFETY: inside our reservation.
        let page = unsafe { VirtualAlloc(base as *const _, 0x1000, MEM_COMMIT, PAGE_READWRITE) } as usize;
        assert_eq!(page, base);
        assert!(put::<u32>(base, 7));
        assert_eq!(get::<u32>(base), Some(7));
        // SAFETY: our own page, no reference into it remains.
        assert_ne!(unsafe { VirtualFree(base as *mut _, 0x1000, MEM_DECOMMIT) }, 0);
        assert_eq!(get::<u32>(base), None, "a copy from a page gone fails");
        assert!(!advisory_readable(base, 4));
        assert_eq!(get::<u32>(base), None);
        // Kept again (committed), then gone: the write copy fails too.
        // SAFETY: inside our reservation.
        assert_eq!(
            unsafe { VirtualAlloc(base as *const _, 0x1000, MEM_COMMIT, PAGE_READWRITE) } as usize,
            base
        );
        assert_eq!(get::<u32>(base), Some(0));
        // SAFETY: our own page, no reference into it remains.
        assert_ne!(unsafe { VirtualFree(base as *mut _, 0x1000, MEM_DECOMMIT) }, 0);
        assert!(!put::<u32>(base, 9), "a copy into a page gone fails");
        // SAFETY: our own reservation.
        unsafe { VirtualFree(base as *mut _, 0, MEM_RELEASE) };
        forget(base);
    }

    #[test]
    fn a_write_into_a_page_made_read_only_since_fails() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: a fresh allocation of ours.
        let base = unsafe { VirtualAlloc(std::ptr::null(), 0x1000, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) } as usize;
        assert_ne!(base, 0);
        assert!(put::<u32>(base, 5), "kept as read-write");
        let mut old = 0u32;
        // SAFETY: our own page.
        assert_ne!(
            unsafe { VirtualProtect(base as *const _, 0x1000, PAGE_READONLY, &mut old) },
            0
        );
        assert!(
            !put::<u32>(base, 6),
            "the kept answer is stale: the copy faults and fails"
        );
        assert_eq!(get::<u32>(base), Some(5), "nothing written");
        assert!(!put::<u32>(base, 6), "asked again: read-only");
        // SAFETY: our own allocation.
        unsafe { VirtualFree(base as *mut _, 0, MEM_RELEASE) };
        forget(base);
    }

    #[test]
    fn guard_and_no_access_refused() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        for protect in [PAGE_NOACCESS, PAGE_READWRITE | PAGE_GUARD] {
            // SAFETY: a fresh allocation of ours.
            let base = unsafe { VirtualAlloc(std::ptr::null(), 0x1000, MEM_RESERVE | MEM_COMMIT, protect) } as usize;
            assert_ne!(base, 0);
            assert!(!advisory_readable(base, 4));
            assert!(!advisory_writable(base, 4));
            assert_eq!(get::<u32>(base), None);
            assert!(!put::<u32>(base, 1));
            // SAFETY: our own allocation.
            unsafe { VirtualFree(base as *mut _, 0, MEM_RELEASE) };
            forget(base);
        }
    }

    #[test]
    fn read_only_is_readable_not_writable() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: a fresh allocation of ours.
        let base = unsafe { VirtualAlloc(std::ptr::null(), 0x1000, MEM_RESERVE | MEM_COMMIT, PAGE_READONLY) } as usize;
        assert_ne!(base, 0);
        assert!(advisory_readable(base, 4));
        assert!(!advisory_writable(base, 4));
        assert_eq!(get::<u32>(base), Some(0));
        assert!(!put::<u32>(base, 1));
        // SAFETY: our own allocation.
        unsafe { VirtualFree(base as *mut _, 0, MEM_RELEASE) };
        forget(base);
    }

    /// The copy runs forward: a source overlapping the destination would be
    /// read after being overwritten, so it is refused, buffer untouched.
    #[test]
    fn overlapping_source_and_buffer_are_refused() {
        let mut data = [1u8, 2, 3, 4, 5, 6, 7, 8];
        let at = data.as_ptr() as usize;
        assert!(!get_bytes(at, &mut data[1..]), "source below the buffer");
        assert!(!get_bytes(at + 1, &mut data[..7]), "source above the buffer");
        assert!(!get_bytes(at, &mut data[..]), "the same bytes");
        assert_eq!(data, [1, 2, 3, 4, 5, 6, 7, 8]);
        let (head, tail) = data.split_at_mut(4);
        assert!(get_bytes(head.as_ptr() as usize, tail), "side by side is fine");
        assert_eq!(data, [1, 2, 3, 4, 1, 2, 3, 4]);
        let src = [9u8, 9, 9, 9];
        assert!(
            !put_bytes(src.as_ptr() as usize + 1, &src),
            "a write over its own bytes"
        );
        assert!(overlap(10, 13, 4) && overlap(13, 10, 4) && !overlap(10, 14, 4) && !overlap(14, 10, 4));
        assert!(!overlap(usize::MAX - 1, 0, 4));
    }

    #[test]
    fn the_handler_registers_in_this_process() {
        assert!(handler_registered());
    }

    #[test]
    fn a_failed_registration_is_kept_and_refuses_every_copy() {
        let cell = OnceLock::new();
        let mut calls = 0;
        assert!(!registered_once(&cell, || {
            calls += 1;
            false
        }));
        assert!(!registered_once(&cell, || panic!("registered once only")));
        assert_eq!(calls, 1);
        let mut data = [1u8, 2, 3, 4];
        let at = data.as_mut_ptr() as usize;
        let mut buf = [0u8; 4];
        assert!(!read_bytes_if(false, at, &mut buf), "no copy without the handler");
        assert_eq!(buf, [0; 4]);
        assert!(!write_bytes_if(false, at, &[9, 9, 9, 9]), "no copy without the handler");
        assert_eq!(data, [1, 2, 3, 4]);
        assert!(read_bytes_if(true, at, &mut buf));
        assert_eq!(buf, [1, 2, 3, 4]);
    }

    #[test]
    fn the_raw_read_check_keeps_only_the_image() {
        let image = Region {
            start: 0,
            end: 1,
            protect: PAGE_READWRITE,
            kind: MEM_IMAGE,
            at_us: 0,
        };
        let private = Region {
            kind: windows_sys::Win32::System::Memory::MEM_PRIVATE,
            ..image
        };
        let view = Region {
            kind: windows_sys::Win32::System::Memory::MEM_MAPPED,
            ..image
        };
        for (r, raw) in [(image, true), (private, false), (view, false)] {
            assert_eq!(may_answer(&r, Use::Raw), raw);
            assert!(!may_answer(&r, Use::Write), "a raw write always asks again");
            assert!(may_answer(&r, Use::GuardedRead));
            assert!(may_answer(&r, Use::GuardedWrite));
        }
    }
}
