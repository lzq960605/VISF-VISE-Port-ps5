//! Fork, tests only: says where a test process broke. On an access violation it writes the address, the module
//! and the stack to a file and to stderr, and lets the crash go on as it would. Nothing of this is in the DLL.
//!
//! The file is `visf-crash-<pid>.txt` in the temp folder, or the one in `VISF_CRASH_NOTE`. It is only made when
//! something breaks. It says nothing about a fast fail (`0xC0000409`, a Rust abort): Windows tells nobody.

use std::ffi::c_void;
use std::fmt::Write;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

const ACCESS: u32 = 0xC000_0005;
const HEAP: u32 = 0xC000_0374;
const ILLEGAL: u32 = 0xC000_001D;
const APPEND: u32 = 4;
const OPEN_ALWAYS: u32 = 4;
const STDERR: u32 = -12i32 as u32;

#[repr(C)]
struct Record {
    code: u32,
    flags: u32,
    next: *mut Record,
    address: usize,
    count: u32,
    info: [usize; 15],
}
#[repr(C)]
struct Pointers {
    record: *const Record,
    context: *const u8,
}

// `pack.rs` declares two of these with other pointer types.
#[allow(clashing_extern_declarations)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn AddVectoredExceptionHandler(first: u32, f: extern "system" fn(*const Pointers) -> i32) -> *mut c_void;
    fn RtlCaptureStackBackTrace(skip: u32, n: u32, out: *mut usize, hash: *mut u32) -> u16;
    fn GetModuleHandleExW(flags: u32, address: usize, out: *mut usize) -> i32;
    fn GetModuleFileNameW(module: usize, out: *mut u16, n: u32) -> u32;
    fn GetCurrentThreadId() -> u32;
    fn GetCurrentProcessId() -> u32;
    fn CreateFileW(name: *const u16, access: u32, share: u32, sec: usize, how: u32, attr: u32, template: usize) -> isize;
    fn WriteFile(file: isize, from: *const u8, n: u32, done: *mut u32, overlapped: usize) -> i32;
    fn GetStdHandle(which: u32) -> isize;
    fn CloseHandle(h: isize) -> i32;
    fn SetErrorMode(mode: u32) -> u32;
}

/// Text on the stack: the heap may be what broke. What does not fit is dropped.
struct Text {
    len: usize,
    buf: [u8; 4096],
}
impl Text {
    fn new() -> Self {
        Self { len: 0, buf: [0; 4096] }
    }
}
impl Write for Text {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        let n = s.len().min(self.buf.len() - self.len);
        self.buf[self.len..self.len + n].copy_from_slice(&s.as_bytes()[..n]);
        self.len += n;
        Ok(())
    }
}

/// Made before `main`, so that nothing has to be put together while it breaks.
static FILE: OnceLock<Vec<u16>> = OnceLock::new();
static BUSY: AtomicBool = AtomicBool::new(false);
static NOTES: AtomicU32 = AtomicU32::new(0);

fn save(t: &Text) {
    let mut done = 0;
    unsafe {
        WriteFile(GetStdHandle(STDERR), t.buf.as_ptr(), t.len as u32, &mut done, 0);
        if let Some(name) = FILE.get() {
            let f = CreateFileW(name.as_ptr(), APPEND, 3, 0, OPEN_ALWAYS, 0x80, 0);
            if f != -1 {
                WriteFile(f, t.buf.as_ptr(), t.len as u32, &mut done, 0);
                CloseHandle(f);
            }
        }
    }
}

/// `module.dll+0x1234`
fn place(t: &mut Text, address: usize) {
    let (mut module, mut name) = (0usize, [0u16; 300]);
    // By address, and without holding on to it.
    if unsafe { GetModuleHandleExW(6, address, &mut module) } == 0 || module == 0 {
        let _ = writeln!(t, "  {address:#x}");
        return;
    }
    let n = unsafe { GetModuleFileNameW(module, name.as_mut_ptr(), 300) } as usize;
    let from = name[..n].iter().rposition(|&c| c == u16::from(b'\\')).map_or(0, |i| i + 1);
    let _ = t.write_str("  ");
    for c in char::decode_utf16(name[from..n].iter().copied()) {
        let _ = t.write_char(c.unwrap_or('?'));
    }
    let _ = writeln!(t, "+{:#x}", address - module);
}

/// In three parts, the surest first: each one asks more of a process that is broken.
extern "system" fn note(p: *const Pointers) -> i32 {
    let (r, context) = unsafe { (&*(*p).record, (*p).context) };
    if !matches!(r.code, ACCESS | HEAP | ILLEGAL) || BUSY.swap(true, Ordering::Acquire) {
        return 0;
    }
    // A few are enough, if somebody handles them.
    if NOTES.fetch_add(1, Ordering::Relaxed) < 8 {
        let mut stack = [0usize; 48];
        let n = unsafe { RtlCaptureStackBackTrace(0, 48, stack.as_mut_ptr(), std::ptr::null_mut()) } as usize;
        let reg = |at: usize| unsafe { (context.add(at) as *const u64).read_unaligned() };
        let mut t = Text::new();
        let (pid, tid) = unsafe { (GetCurrentProcessId(), GetCurrentThreadId()) };
        let (kind, target) = if r.code == ACCESS { (r.info[0], r.info[1]) } else { (0, 0) };
        let _ = writeln!(t, "\n== VISF crash note: code {:#x} pid {pid} thread {tid}", r.code);
        let _ = writeln!(t, "at {:#x}, kind {kind} (0 read, 1 write, 8 run), target {target:#x}", r.address);
        for (name, at) in [("rsp", 0x98), ("rax", 0x78), ("rcx", 0x80), ("rdx", 0x88), ("rbx", 0x90), ("rsi", 0xA8), ("rdi", 0xB0), ("r8", 0xB8), ("r9", 0xC0)] {
            let _ = write!(t, "{name} {:#x} ", reg(at));
        }
        let _ = writeln!(t);
        save(&t);
        let mut t = Text::new();
        let _ = writeln!(t, "in");
        place(&mut t, r.address);
        let _ = writeln!(t, "stack, from this note outwards");
        for a in &stack[..n] {
            place(&mut t, *a);
        }
        save(&t);
        // libtest gives each thread the name of its test.
        let mut t = Text::new();
        let _ = writeln!(t, "test {:?}", std::thread::current().name());
        save(&t);
    }
    BUSY.store(false, Ordering::Release);
    0
}

extern "C" fn arm() {
    use std::os::windows::ffi::OsStrExt;
    let file = std::env::var_os("VISF_CRASH_NOTE").map_or_else(|| std::env::temp_dir().join(format!("visf-crash-{}.txt", std::process::id())), Into::into);
    let _ = FILE.set(file.as_os_str().encode_wide().chain([0]).collect());
    unsafe { AddVectoredExceptionHandler(1, note) };
}
/// Run by the C runtime before `main`: libtest has no place for it.
#[used]
#[unsafe(link_section = ".CRT$XCU")]
static ARM: extern "C" fn() = arm;

/// Breaks a process of its own on purpose: it still ends as it would, and the note says where.
#[test]
fn a_crash_leaves_a_note() {
    const NAME: &str = "crash_note::a_crash_leaves_a_note";
    if std::env::var("VISF_CRASH_CASE").as_deref() == Ok(NAME) {
        // No dialog of Windows.
        unsafe { SetErrorMode(3) };
        unsafe { (std::hint::black_box(0x10usize) as *mut u32).write_volatile(1) };
        unreachable!();
    }
    let file = std::env::temp_dir().join(format!("visf-crash-test-{}.txt", std::process::id()));
    let _ = std::fs::remove_file(&file);
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args([NAME, "--exact", "--test-threads=1", "--nocapture"])
        .env("VISF_CRASH_CASE", NAME)
        .env("VISF_CRASH_NOTE", &file)
        .output()
        .unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    let _ = std::fs::remove_file(&file);
    assert_eq!(out.status.code().map(|c| c as u32), Some(ACCESS), "the crash goes on");
    assert_eq!(text.matches("== VISF crash note: code 0xc0000005").count(), 1, "{text}");
    assert!(text.contains("kind 1 (0 read, 1 write, 8 run), target 0x10\n"), "{text}");
    let exe = std::env::current_exe().unwrap().file_name().unwrap().to_string_lossy().into_owned();
    assert!(text.contains(&format!("in\n  {exe}+0x")), "{text}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("== VISF crash note"), "on stderr too");
}
