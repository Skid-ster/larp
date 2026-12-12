#[cfg(test)]
mod tests {
    use super::{line, text};
    use std::io::{Error, ErrorKind, Write};

    /// A pipe whose reader is gone, or a file on a full disk.
    struct Closed;

    impl Write for Closed {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(Error::new(ErrorKind::BrokenPipe, "the pipe is being closed"))
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Err(Error::new(ErrorKind::BrokenPipe, "the pipe is being closed"))
        }
    }

    /// `writeln!(..).unwrap()`, what `println!` amounts to, panics on such
    /// a writer; a line said here is dropped and the caller goes on.
    #[test]
    fn a_line_that_cannot_be_written_is_dropped() {
        assert!(std::panic::catch_unwind(|| writeln!(Closed, "settings menu: {}", 1).unwrap()).is_err());
        line(&mut Closed, format_args!("settings menu: {}", 1));
        text(&mut Closed, format_args!("larp: unhandled exception {:#x}", 0xc000_0005u32));
    }

    /// A line goes out whole with its line end; text as it is.
    #[test]
    fn a_line_has_its_line_end_and_text_has_none() {
        let mut to = Vec::new();
        line(&mut to, format_args!("console        {}", "Series S"));
        line(&mut to, format_args!(""));
        text(&mut to, format_args!("  #{:<2} {}", 0, "larp.exe+0x10"));
        assert_eq!(String::from_utf8(to).unwrap(), "console        Series S\n\n  #0  larp.exe+0x10");
    }
}
