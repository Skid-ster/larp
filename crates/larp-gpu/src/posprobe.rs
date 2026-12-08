//! The guest-memory position probe (`LARP_POS_PROBE`): once a second, three
//! consecutive `f32` (a position) at each listed title address, logged as
//! `POS t=<age_s> <entry>=<x>,<y>,<z> ...`, for finding the vehicle / player
//! transform offset by a live scan.
//!
//! `LARP_POS_PROBE` is a comma-separated list of entries, each one of:
//!
//! - a hex address (`0x14A2B3C0`; the `0x` is optional): an absolute title
//!   address;
//! - `R<hex>`: a title address as an RVA, `titleBase + hex`;
//! - `[R]<hex>` then `->+<hexoff>` one or more times: read the `u64`
//!   little-endian pointer at the address, add `hexoff`, and go on with the
//!   next step; the position is read at the last address. For example
//!   `R0xA210D10->+0x0->+0xF0`;
//! - `R<idx>*<stride>+<base>+<off>`: read the `u32` index at
//!   `titleBase+idx`, and read the position at
//!   `titleBase+base + index*stride + off`.
//!
//! Unset or empty: nothing runs - no thread and no line. Set: one thread,
//! named `larp-pos-probe`, which reads each entry through
//! [`crate::host::read_title`], the kernel-checked read the heap feed and
//! the write-combined heap's check use for title memory: an address that is
//! not mapped logs `?` and never faults the process, and a chain stops at
//! `?` at the first step whose pointer is null or not readable.
//!
//! A flat entry that is not a hex address is an error that reads nothing (as
//! before); a new-form entry (`R...`, a chain, an index form) that does not
//! parse is logged once and skipped, the others sampled.
//!
//! `titleBase` is the base of the title's main image, found among the
//! process's modules ([`title_base`]) and logged once at probe start as
//! `POSPROBE base=0x... entries=<n>`.
//!
//! [`start`] runs from `host::tick` (the first frame begun or submission),
//! once: a CRT initializer would need its object to be linked and kept,
//! which an unreferenced module's is not (a static in `.CRT$XCU` was
//! dropped in a test link of the same toolchain), while `tick` is already
//! on the path every run takes and needs one call.

use std::time::{Duration, Instant};

/// The environment variable.
const VAR: &str = "LARP_POS_PROBE";
/// Between samples.
const EVERY: Duration = Duration::from_secs(1);

/// Starts the probe, once: the first call reads the environment and, when it
/// lists entries, starts the thread; later calls do nothing.
pub(crate) fn start() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        // The one read when off; then nothing at all.
        let Some(value) = std::env::var_os(VAR) else {
            return;
        };
        let value = value.to_string_lossy().into_owned();
        match parse(Some(&value)) {
            Ok(list) => {
                for (entry, why) in &list.skipped {
                    tracing::warn!(%entry, %why, "position probe: entry skipped");
                }
                if list.entries.is_empty() {
                    return;
                }
                let base = title_base();
                match base {
                    Some(base) => {
                        tracing::info!("POSPROBE base=0x{base:X} entries={}", list.entries.len());
                    }
                    None => tracing::warn!(
                        "POSPROBE base unknown (no title image among the process's modules); \
                         R entries sample ?"
                    ),
                }
                let thread = std::thread::Builder::new()
                    .name("larp-pos-probe".into())
                    .spawn(move || sample(list.entries, base));
                if let Err(e) = thread {
                    tracing::warn!(error = %e, "position probe: thread not started");
                }
            }
            Err(error) => {
                tracing::warn!(%error, "position probe: LARP_POS_PROBE not read; nothing sampled");
            }
        }
    });
}

/// The probe thread: a line a second, forever.
fn sample(entries: Vec<Entry>, base: Option<usize>) {
    let start = Instant::now();
    loop {
        std::thread::sleep(EVERY);
        tracing::info!("{}", line(start.elapsed(), &entries, base));
    }
}

/// One `LARP_POS_PROBE` entry: where a position is read.
#[derive(Debug, PartialEq, Eq)]
enum Entry {
    /// `[0x]<hex>`: an absolute title address.
    At(usize),
    /// `[R]<hex>` and then `->+<off>` steps: each step reads the `u64`
    /// pointer at the address and adds its offset; the position is at the
    /// end.
    Chain { start: Start, steps: Vec<usize> },
    /// `R<idx>*<stride>+<base>+<off>`: the `u32` index at `titleBase+idx`
    /// picks the record `titleBase+base + index*stride`, and `off` is added.
    Indexed {
        index: usize,
        stride: usize,
        base: usize,
        offset: usize,
    },
}

/// Where an [`Entry::Chain`] starts.
#[derive(Debug, PartialEq, Eq)]
enum Start {
    /// An absolute title address.
    At(usize),
    /// An RVA: `titleBase + rva`.
    Rva(usize),
}

impl std::fmt::Display for Entry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Entry::At(at) => write!(f, "0x{at:08X}"),
            Entry::Chain { start, steps } => {
                match start {
                    Start::At(at) => write!(f, "0x{at:08X}")?,
                    Start::Rva(rva) => write!(f, "R0x{rva:X}")?,
                }
                for off in steps {
                    write!(f, "->+0x{off:X}")?;
                }
                Ok(())
            }
            Entry::Indexed {
                index,
                stride,
                base,
                offset,
            } => write!(f, "R0x{index:X}*0x{stride:X}+0x{base:X}+0x{offset:X}"),
        }
    }
}

/// What the environment lists: the entries to sample, and the new-form
/// entries that did not parse (each logged once and skipped).
#[derive(Debug, Default)]
struct Parsed {
    entries: Vec<Entry>,
    skipped: Vec<(String, String)>,
}

/// The entries `LARP_POS_PROBE` lists: empty when unset or empty; an error
/// naming the flat entry that is not a hex address (which reads nothing, as
/// before). A new-form entry that does not parse is put in `skipped`.
fn parse(value: Option<&str>) -> Result<Parsed, String> {
    let Some(list) = value.map(str::trim).filter(|v| !v.is_empty()) else {
        return Ok(Parsed::default());
    };
    let mut parsed = Parsed::default();
    for (i, entry) in list.split(',').enumerate() {
        let entry = entry.trim();
        if is_expression(entry) {
            match expression(entry) {
                Ok(entry) => parsed.entries.push(entry),
                Err(why) => parsed.skipped.push((entry.to_owned(), why)),
            }
        } else {
            let hex = entry
                .strip_prefix("0x")
                .or_else(|| entry.strip_prefix("0X"))
                .unwrap_or(entry);
            if hex.is_empty() || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(format!("entry {} ({entry:?}) is not a hex address", i + 1));
            }
            match usize::from_str_radix(hex, 16) {
                Ok(at) => parsed.entries.push(Entry::At(at)),
                Err(e) => return Err(format!("entry {} ({entry:?}): {e}", i + 1)),
            }
        }
    }
    Ok(parsed)
}

/// Whether `entry` asks for a new form (`R...`, a chain, an index form):
/// those that do not parse are skipped one by one, where a flat entry's error
/// still reads nothing.
fn is_expression(entry: &str) -> bool {
    strip_r(entry).is_some() || entry.contains("->") || entry.contains('*')
}

/// `text` without a leading `R` (either case), the marker of an RVA entry.
fn strip_r(text: &str) -> Option<&str> {
    text.strip_prefix('R').or_else(|| text.strip_prefix('r'))
}

/// One new-form entry: `[R]<hex>` with `->+<off>` steps, or
/// `R<idx>*<stride>+<base>+<off>`.
fn expression(text: &str) -> Result<Entry, String> {
    // The index form: no chain steps after it.
    if let Some(rest) = strip_r(text)
        && let Some((index, rest)) = rest.split_once('*')
    {
        let index = hex(index)?;
        let mut parts = rest.split('+');
        let stride = hex(parts.next().unwrap_or_default())?;
        let base = hex(parts.next().ok_or("the index form needs +<base>")?)?;
        let offset = hex(parts.next().ok_or("the index form needs +<off>")?)?;
        if parts.next().is_some() {
            return Err("the index form is R<idx>*<stride>+<base>+<off>, nothing after".into());
        }
        return Ok(Entry::Indexed {
            index,
            stride,
            base,
            offset,
        });
    }
    // `[R]<hex>` and then `->+<off>` steps.
    let (head, mut rest) = match text.find("->") {
        Some(i) => (&text[..i], &text[i..]),
        None => (text, ""),
    };
    let start = match strip_r(head) {
        Some(rva) => Start::Rva(hex(rva)?),
        None => Start::At(hex(head)?),
    };
    let mut steps = Vec::new();
    while !rest.is_empty() {
        let step = rest.strip_prefix("->").ok_or("expected ->+<off>")?;
        let step = step.strip_prefix('+').ok_or("expected + after ->")?;
        let (off, next) = match step.find("->") {
            Some(i) => (&step[..i], &step[i..]),
            None => (step, ""),
        };
        steps.push(hex(off)?);
        rest = next;
    }
    match (start, steps.is_empty()) {
        // A bare absolute hex is the flat form, with its line as before.
        (Start::At(at), true) => Ok(Entry::At(at)),
        (start, _) => Ok(Entry::Chain { start, steps }),
    }
}

/// A hex number, `0x` optional.
fn hex(text: &str) -> Result<usize, String> {
    let digits = text
        .strip_prefix("0x")
        .or_else(|| text.strip_prefix("0X"))
        .unwrap_or(text);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("{text:?} is not a hex number"));
    }
    usize::from_str_radix(digits, 16).map_err(|e| format!("{text:?}: {e}"))
}

/// The address a position is read at for `entry`, or `None` if a pointer on
/// the way is null or a page is not readable. Every read goes through
/// `read`: the kernel-checked title read, or a test's buffer.
fn resolve(
    entry: &Entry,
    base: Option<usize>,
    read: &mut impl FnMut(usize, &mut [u8]) -> bool,
) -> Option<usize> {
    match entry {
        Entry::At(at) => Some(*at),
        Entry::Chain { start, steps } => {
            let mut at = match start {
                Start::At(at) => *at,
                Start::Rva(rva) => base?.wrapping_add(*rva),
            };
            for &off in steps {
                let mut bytes = [0u8; 8];
                if !read(at, &mut bytes) {
                    return None;
                }
                let pointer = u64::from_le_bytes(bytes) as usize;
                if pointer == 0 {
                    return None;
                }
                at = pointer.wrapping_add(off);
            }
            Some(at)
        }
        Entry::Indexed {
            index,
            stride,
            base: base_rva,
            offset,
        } => {
            let mut bytes = [0u8; 4];
            if !read(base?.wrapping_add(*index), &mut bytes) {
                return None;
            }
            let index = u32::from_le_bytes(bytes) as usize;
            Some(
                base?
                    .wrapping_add(*base_rva)
                    .wrapping_add(index.wrapping_mul(*stride))
                    .wrapping_add(*offset),
            )
        }
    }
}

/// Three consecutive little-endian `f32` at title address `at`: a position,
/// at whatever offset of a transform it lies. `None` if a page of the 12
/// bytes is not readable.
fn position(at: usize) -> Option<[f32; 3]> {
    let mut bytes = [0u8; 12];
    if !crate::host::read_title(at as *const u8, &mut bytes) {
        return None;
    }
    let f = |i: usize| f32::from_le_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]);
    Some([f(0), f(4), f(8)])
}

/// One `POS` line: the age in seconds and, per entry, the position there
/// (or `?` if it cannot be read).
fn line(age: Duration, entries: &[Entry], base: Option<usize>) -> String {
    let mut line = format!("POS t={:.1}", age.as_secs_f64());
    let mut read = |at: usize, dst: &mut [u8]| crate::host::read_title(at as *const u8, dst);
    for entry in entries {
        match resolve(entry, base, &mut read).and_then(position) {
            Some([x, y, z]) => line.push_str(&format!(" {entry}={x},{y},{z}")),
            None => line.push_str(&format!(" {entry}=?")),
        }
    }
    line
}

/// The title's main image base: the largest module of the process other than
/// our own executable.
///
/// The title is mapped into this process by the app (`larp_loader` maps it as
/// a DLL), so it is a module like the system's; `larp-gpu` is handed no title
/// base of its own (the runtime's record, `larp-hle`'s `main_image`, is in a
/// crate that depends on this one, so it cannot be read here). The title's
/// main image is far larger than any other module, ours and the system's
/// included; the base is logged at probe start so a scan can check it
/// against the app's `mapped at` line.
fn title_base() -> Option<usize> {
    use windows_sys::Win32::Foundation::HMODULE;
    use windows_sys::Win32::System::ProcessStatus::EnumProcessModules;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    // SAFETY: the main module of this process.
    let main =
        unsafe { windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(std::ptr::null()) }
            as usize;
    let mut modules = [std::ptr::null_mut::<std::ffi::c_void>(); 1024];
    let mut needed = 0u32;
    // SAFETY: the current process, an array of module handles, its size in bytes.
    let listed = unsafe {
        EnumProcessModules(
            GetCurrentProcess(),
            modules.as_mut_ptr(),
            std::mem::size_of_val(&modules) as u32,
            &mut needed,
        )
    };
    if listed == 0 {
        return None;
    }
    let count = (needed as usize / std::mem::size_of::<HMODULE>()).min(modules.len());
    modules[..count]
        .iter()
        .map(|&module| module as usize)
        .filter(|&base| base != 0 && base != main)
        .filter_map(|base| size_of_image(base).map(|size| (size, base)))
        .max()
        .map(|(_, base)| base)
}

/// The `SizeOfImage` of the PE image at `base`, if its headers are readable
/// (a module may be unloaded between the listing and this read).
fn size_of_image(base: usize) -> Option<u32> {
    // One dword of the image, through the fault-catching in-place read: the
    // headers of a module listed a moment ago may be gone.
    let word = |at: usize| -> Option<u32> {
        let mut bytes = [0u8; 4];
        if !crate::safecopy::copy_known(at as *const u8, bytes.as_mut_ptr(), bytes.len()) {
            return None;
        }
        Some(u32::from_le_bytes(bytes))
    };
    // `e_lfanew` at 0x3c, the NT signature there, and the optional header's
    // `SizeOfImage` at the same offset in PE32 and PE32+.
    let e_lfanew = word(base.checked_add(0x3c)?)? as usize;
    let nt = base.checked_add(e_lfanew)?;
    if word(nt)? != 0x0000_4550 {
        return None;
    }
    word(nt.checked_add(4 + 20 + 56)?)
}

#[cfg(test)]
mod tests {
    use super::{Entry, Start, line, parse, position, resolve, size_of_image};
    use std::time::Duration;

    /// The one entry `text` parses to.
    fn one(text: &str) -> Entry {
        let mut list = parse(Some(text)).unwrap();
        assert!(
            list.skipped.is_empty(),
            "{text}: skipped {:?}",
            list.skipped
        );
        assert_eq!(list.entries.len(), 1, "{text}");
        list.entries.pop().unwrap()
    }

    /// Reads from `mem`, which stands for the title's memory from `origin`.
    fn buffer(mem: &[u8], origin: usize) -> impl FnMut(usize, &mut [u8]) -> bool + '_ {
        move |at, dst| match at
            .checked_sub(origin)
            .and_then(|i| mem.get(i..i + dst.len()))
        {
            Some(bytes) => {
                dst.copy_from_slice(bytes);
                true
            }
            None => false,
        }
    }

    #[test]
    fn a_hex_list_is_read_with_or_without_0x() {
        let list = parse(Some("0x14A2B3C0, 0x1C4D5E60")).unwrap();
        assert_eq!(
            list.entries,
            vec![Entry::At(0x14A2_B3C0), Entry::At(0x1C4D_5E60)]
        );
        let list = parse(Some("14a2b3c0,1C4D5E60\r\n")).unwrap();
        assert_eq!(
            list.entries,
            vec![Entry::At(0x14A2_B3C0), Entry::At(0x1C4D_5E60)]
        );
        assert_eq!(
            parse(Some(" 0X10 ")).unwrap().entries,
            vec![Entry::At(0x10)]
        );
    }

    #[test]
    fn a_garbage_flat_entry_is_an_error_naming_it() {
        let error = parse(Some("0x14A2B3C0,not_hex")).unwrap_err();
        assert!(error.contains("not_hex"), "{error}");
        assert!(parse(Some("0x")).is_err());
        assert!(parse(Some("0x1,,0x2")).is_err());
        assert!(parse(Some("0x1,0x10000000000000000")).is_err());
    }

    #[test]
    fn unset_or_empty_is_disabled() {
        for value in [None, Some(""), Some(" \t\r\n")] {
            let list = parse(value).unwrap();
            assert!(list.entries.is_empty(), "{value:?}");
            assert!(list.skipped.is_empty(), "{value:?}");
        }
    }

    #[test]
    fn every_form_parses() {
        assert_eq!(one("0x1234"), Entry::At(0x1234));
        assert_eq!(
            one("R0xA210D10"),
            Entry::Chain {
                start: Start::Rva(0xA210_D10),
                steps: vec![]
            }
        );
        assert_eq!(
            one("0xAB56E38->+0x30->+0x9C"),
            Entry::Chain {
                start: Start::At(0xAB56_E38),
                steps: vec![0x30, 0x9C]
            }
        );
        assert_eq!(
            one("R0xA210D10->+0x0->+0xF0"),
            Entry::Chain {
                start: Start::Rva(0xA210_D10),
                steps: vec![0, 0xF0]
            }
        );
        assert_eq!(
            one("R0xA210D10*0x730+0xA94BBB0+0xF0"),
            Entry::Indexed {
                index: 0xA210_D10,
                stride: 0x730,
                base: 0xA94_BBB0,
                offset: 0xF0
            }
        );
        // The marker's case does not matter; hex digits never did.
        assert_eq!(
            one("r0x10->+0x8"),
            Entry::Chain {
                start: Start::Rva(0x10),
                steps: vec![8]
            }
        );
    }

    #[test]
    fn a_bad_expression_is_skipped_and_the_others_are_kept() {
        let list = parse(Some("0x1000,R0x10->,Rxyz,R0x10*0x730+0x100,0x2000")).unwrap();
        assert_eq!(list.entries, vec![Entry::At(0x1000), Entry::At(0x2000)]);
        let skipped: Vec<&str> = list.skipped.iter().map(|(e, _)| e.as_str()).collect();
        assert_eq!(skipped, ["R0x10->", "Rxyz", "R0x10*0x730+0x100"]);
    }

    #[test]
    fn an_entry_prints_as_it_was_given() {
        assert_eq!(one("0x1234").to_string(), "0x00001234");
        assert_eq!(one("R0x10->+0x8").to_string(), "R0x10->+0x8");
        assert_eq!(
            one("R0x10*0x20+0x30+0x40").to_string(),
            "R0x10*0x20+0x30+0x40"
        );
    }

    #[test]
    fn a_chain_follows_pointers_and_adds_offsets() {
        let mut mem = vec![0u8; 0x100];
        mem[0x10..0x18].copy_from_slice(&0x40u64.to_le_bytes());
        mem[0x48..0x50].copy_from_slice(&0x80u64.to_le_bytes());
        let entry = one("0x10->+0x8->+0x0");
        assert_eq!(resolve(&entry, None, &mut buffer(&mem, 0)), Some(0x80));
    }

    #[test]
    fn a_chain_stops_at_a_null_or_unreadable_pointer() {
        let mem = vec![0u8; 0x100]; // the pointer at 0x10 is null
        assert_eq!(
            resolve(&one("0x10->+0x8"), None, &mut buffer(&mem, 0)),
            None
        );
        // The first read is not mapped at all.
        assert_eq!(
            resolve(&one("0x1000->+0x8"), None, &mut buffer(&mem, 0)),
            None
        );
    }

    #[test]
    fn an_r_entry_reads_at_the_base_plus_rva() {
        let mut mem = vec![0u8; 0x100];
        mem[0x10..0x18].copy_from_slice(&0x1040u64.to_le_bytes());
        mem[0x48..0x50].copy_from_slice(&0x1080u64.to_le_bytes());
        let entry = one("R0x10->+0x8->+0x0");
        assert_eq!(
            resolve(&entry, Some(0x1000), &mut buffer(&mem, 0x1000)),
            Some(0x1080)
        );
        // No base: nothing is read.
        assert_eq!(resolve(&entry, None, &mut buffer(&mem, 0x1000)), None);
    }

    #[test]
    fn the_index_form_reads_the_index() {
        let mut mem = vec![0u8; 0x100];
        mem[0x20..0x24].copy_from_slice(&3u32.to_le_bytes());
        let entry = one("R0x20*0x730+0x100+0xF0");
        assert_eq!(
            resolve(&entry, Some(0x1000), &mut buffer(&mem, 0x1000)),
            Some(0x1000 + 0x100 + 3 * 0x730 + 0xF0)
        );
        assert_eq!(resolve(&entry, None, &mut buffer(&mem, 0x1000)), None);
    }

    #[test]
    fn the_size_of_image_is_read_from_the_headers() {
        let mut image = vec![0u8; 0x200];
        let base = image.as_mut_ptr() as usize;
        image[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        image[0x80..0x84].copy_from_slice(&0x0000_4550u32.to_le_bytes());
        let size = 0x80 + 4 + 20 + 56;
        image[size..size + 4].copy_from_slice(&0x1234u32.to_le_bytes());
        assert_eq!(size_of_image(base), Some(0x1234));
        // No NT signature: not an image.
        image[0x80..0x84].copy_from_slice(&0u32.to_le_bytes());
        assert_eq!(size_of_image(base), None);
        // Not mapped at all: unreadable, not a fault of the process.
        assert_eq!(size_of_image(1), None);
    }

    #[test]
    fn a_position_is_three_f32_read_from_title_memory() {
        let at = [1.5f32, -2.0, 3.25];
        assert_eq!(position(at.as_ptr() as usize), Some(at));
        // Not mapped: unreadable, not a fault of the process.
        assert_eq!(position(1), None);
    }

    #[test]
    fn a_line_names_each_entry_and_marks_what_cannot_be_read() {
        let at = [1.0f32, 2.0, 3.0];
        let addr = at.as_ptr() as usize;
        let line = line(
            Duration::from_millis(1500),
            &[Entry::At(addr), Entry::At(1)],
            None,
        );
        assert!(line.starts_with("POS t=1.5 "), "{line}");
        assert!(line.contains(&format!("0x{addr:08X}=1,2,3")), "{line}");
        assert!(line.contains("0x00000001=?"), "{line}");
    }
}
