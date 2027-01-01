//! Writing to a device that takes its time.
//!
//! hidapi gives a write one second, and its Rust crate has no way to change
//! that. One keyboard's maker counts on two (`kb_core::shinetek`), so its
//! packets go out through a handle of their own, here. A write that is not
//! taken in time is called off, and Windows is done with it before the call
//! returns: the handle can be used again.

#[cfg(windows)]
pub use windows_only::SlowWriter;

#[cfg(windows)]
mod windows_only {
    use std::io;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::time::Duration;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{ERROR_IO_PENDING, GENERIC_WRITE, HANDLE, WAIT_OBJECT_0, WIN32_ERROR};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, WriteFile, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
    use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

    fn win_err(e: windows::core::Error) -> io::Error {
        match WIN32_ERROR::from_error(&e) {
            Some(code) => io::Error::from_raw_os_error(code.0 as i32),
            None => io::Error::other(e),
        }
    }

    /// A device opened for writing, beside whoever else has it open.
    #[derive(Debug)]
    pub struct SlowWriter {
        device: OwnedHandle,
        event: OwnedHandle,
    }

    impl SlowWriter {
        /// Open the device at `path`. Nothing is sent to it.
        pub fn open(path: &str) -> io::Result<Self> {
            let path: Vec<u16> = path.encode_utf16().chain([0]).collect();
            // SAFETY: a NUL-terminated path that outlives the call; no
            // security attributes, no template.
            let device = unsafe {
                CreateFileW(
                    PCWSTR(path.as_ptr()),
                    GENERIC_WRITE.0,
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    None,
                    OPEN_EXISTING,
                    FILE_FLAG_OVERLAPPED,
                    None,
                )
            }
            .map_err(win_err)?;
            // SAFETY: a handle just opened, owned from here on.
            let device = unsafe { OwnedHandle::from_raw_handle(device.0) };
            // SAFETY: no security attributes, no name; reset by hand, as
            // overlapped calls want it.
            let event = unsafe { CreateEventW(None, true, false, PCWSTR::null()) }.map_err(win_err)?;
            // SAFETY: as above.
            let event = unsafe { OwnedHandle::from_raw_handle(event.0) };
            Ok(Self { device, event })
        }

        /// Write `data` in one go and wait up to `wait` for the device to
        /// take it; the bytes written. [`io::ErrorKind::TimedOut`] when it
        /// did not: it may or may not have some of it.
        pub fn write(&mut self, data: &[u8], wait: Duration) -> io::Result<usize> {
            let device = HANDLE(self.device.as_raw_handle());
            let event = HANDLE(self.event.as_raw_handle());
            let mut ov = OVERLAPPED { hEvent: event, ..Default::default() };
            let mut written = 0u32;
            // SAFETY: `data` and `ov` outlive the call: every path below
            // returns only once Windows is done with them.
            if let Err(e) = unsafe { WriteFile(device, Some(data), None, Some(&raw mut ov)) } {
                if WIN32_ERROR::from_error(&e) != Some(ERROR_IO_PENDING) {
                    return Err(win_err(e));
                }
                // One short of INFINITE at the most.
                let ms = u32::try_from(wait.as_millis()).unwrap_or(u32::MAX).min(u32::MAX - 1);
                // SAFETY: a live event handle.
                if unsafe { WaitForSingleObject(event, ms) } != WAIT_OBJECT_0 {
                    // SAFETY: `ov` belongs to the call in flight.
                    let _ = unsafe { CancelIoEx(device, Some(&raw const ov)) };
                    // SAFETY: waits until the call is over, called off or
                    // finished after all.
                    return match unsafe { GetOverlappedResult(device, &ov, &mut written, true) } {
                        Ok(()) => Ok(written as usize),
                        Err(_) => Err(io::ErrorKind::TimedOut.into()),
                    };
                }
            }
            // SAFETY: the call is complete.
            unsafe { GetOverlappedResult(device, &ov, &mut written, false) }.map_err(win_err)?;
            Ok(written as usize)
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::io::Read;
        use std::time::Instant;
        use windows::Win32::Storage::FileSystem::PIPE_ACCESS_INBOUND;
        use windows::Win32::System::Pipes::{CreateNamedPipeW, PIPE_TYPE_MESSAGE, PIPE_WAIT};

        /// A pipe without a buffer: a write is taken when somebody reads.
        #[test]
        fn a_write_nobody_takes_is_called_off_and_the_next_one_goes() {
            let path = format!(r"\\.\pipe\keymotion-slow-write-{}", std::process::id());
            let name: Vec<u16> = path.encode_utf16().chain([0]).collect();
            // SAFETY: a NUL-terminated name; no security attributes.
            let pipe = unsafe {
                CreateNamedPipeW(
                    PCWSTR(name.as_ptr()),
                    PIPE_ACCESS_INBOUND,
                    PIPE_TYPE_MESSAGE | PIPE_WAIT,
                    1,
                    0,
                    0,
                    0,
                    None,
                )
            };
            assert!(!pipe.is_invalid());
            // SAFETY: a handle just made, owned from here on.
            let mut pipe = std::fs::File::from(unsafe { OwnedHandle::from_raw_handle(pipe.0) });
            let mut writer = SlowWriter::open(&path).unwrap();

            let start = Instant::now();
            let e = writer.write(b"first", Duration::from_millis(60)).unwrap_err();
            assert_eq!(e.kind(), io::ErrorKind::TimedOut);
            assert!(start.elapsed() >= Duration::from_millis(50));

            // Somebody reads, late: the same handle still writes, and the
            // one called off never arrives.
            let reader = std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(80));
                let mut got = [0u8; 16];
                let n = pipe.read(&mut got).unwrap();
                got[..n].to_vec()
            });
            assert_eq!(writer.write(b"second", Duration::from_secs(10)).unwrap(), 6);
            assert_eq!(reader.join().unwrap(), b"second");
        }

        #[test]
        fn what_is_not_there_is_not_opened() {
            assert!(SlowWriter::open(r"\\.\pipe\keymotion-nobody-made-this").is_err());
        }
    }
}
