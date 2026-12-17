#[cfg(windows)]
mod platform {
    use std::ffi::c_void;
    use std::ptr::null_mut;
    use std::sync::OnceLock;
    type P = *mut c_void;
    #[repr(C)]
    #[derive(Default)]
    struct Mem {
        total: u64,
        free: u64,
        used: u64,
    }
    #[repr(C)]
    #[derive(Default)]
    struct Host {
        length: u32,
        load: u32,
        total: u64,
        free: u64,
        rest: [u64; 5],
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalMemoryStatusEx(s: *mut Host) -> i32;
        fn LoadLibraryExA(name: *const u8, file: P, flags: u32) -> P;
        fn GetProcAddress(h: P, name: *const u8) -> P;
    }
    type Read = unsafe extern "C" fn(P, *mut Mem) -> i32;
    static DEVICE: OnceLock<Option<(usize, Read)>> = OnceLock::new();
    fn device() -> Option<(usize, Read)> {
        // Load only the installed system NVML library.
        unsafe {
            let lib = LoadLibraryExA(c"nvml.dll".as_ptr().cast(), null_mut(), 0x800);
            if lib.is_null() {
                return None;
            }
            let init = GetProcAddress(lib, c"nvmlInit_v2".as_ptr().cast());
            let get = GetProcAddress(lib, c"nvmlDeviceGetHandleByIndex_v2".as_ptr().cast());
            let read = GetProcAddress(lib, c"nvmlDeviceGetMemoryInfo".as_ptr().cast());
            if init.is_null() || get.is_null() || read.is_null() {
                return None;
            }
            let start: unsafe extern "C" fn() -> i32 = std::mem::transmute(init);
            let handle: unsafe extern "C" fn(u32, *mut P) -> i32 = std::mem::transmute(get);
            let mut p = null_mut();
            if start() != 0 || handle(0, &mut p) != 0 {
                return None;
            }
            Some((p as usize, std::mem::transmute::<P, Read>(read)))
        }
    }
    pub fn sample() -> [u64; 4] {
        let mut host = Host {
            length: std::mem::size_of::<Host>() as u32,
            ..Default::default()
        };
        let mut gpu = Mem::default();
        unsafe {
            GlobalMemoryStatusEx(&mut host);
            if let Some((p, f)) = DEVICE.get_or_init(device) {
                f(*p as P, &mut gpu);
            }
        }
        [
            gpu.used,
            gpu.free,
            host.total.saturating_sub(host.free),
            host.free,
        ]
        .map(|x| x >> 20)
    }
}
#[cfg(windows)]
pub use platform::sample;
#[cfg(not(windows))]
pub fn sample() -> [u64; 4] {
    [0; 4]
}
pub fn watch<T>(f: impl FnOnce() -> T) -> (T, Vec<[u64; 5]>) {
    let (tx, rx) = std::sync::mpsc::channel();
    let start = std::time::Instant::now();
    let read = move || {
        let [a, b, c, d] = sample();
        [start.elapsed().as_millis() as u64, a, b, c, d]
    };
    let first = read();
    let t = std::thread::spawn(move || {
        let mut samples = vec![first];
        while rx.recv_timeout(std::time::Duration::from_millis(100))
            == Err(std::sync::mpsc::RecvTimeoutError::Timeout)
        {
            samples.push(read());
        }
        samples.push(read());
        samples
    });
    let result = f();
    let _ = tx.send(());
    (result, t.join().unwrap())
}
