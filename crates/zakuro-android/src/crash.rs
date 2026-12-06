//! Persistent native crash & fatal signal capture for Android log export.

use std::ffi::CString;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

const MAX_PATH_BYTES: usize = 512;
const ALT_STACK_BYTES: usize = 64 * 1024;

static INSTALLED: AtomicBool = AtomicBool::new(false);
static mut CRASH_PATHS: [[u8; MAX_PATH_BYTES]; 2] = [[0; MAX_PATH_BYTES]; 2];
static mut CRASH_PATH_COUNT: usize = 0;

fn store_path(dir: Option<&Path>) {
    let Some(dir) = dir else { return };
    let path = dir.join("eclipse_crash.log");
    let Ok(c_path) = CString::new(path.to_string_lossy().as_bytes()) else {
        return;
    };
    let bytes = c_path.as_bytes_with_nul();
    if bytes.len() > MAX_PATH_BYTES {
        return;
    }
    unsafe {
        if CRASH_PATH_COUNT < CRASH_PATHS.len() {
            CRASH_PATHS[CRASH_PATH_COUNT][..bytes.len()].copy_from_slice(bytes);
            CRASH_PATH_COUNT += 1;
        }
    }
}

pub fn install(external_dir: Option<&Path>, internal_dir: Option<&Path>) {
    if INSTALLED.swap(true, Ordering::SeqCst) {
        return;
    }
    store_path(external_dir);
    store_path(internal_dir);

    unsafe {
        let stack_mem = libc::mmap(
            std::ptr::null_mut(),
            ALT_STACK_BYTES,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
            -1,
            0,
        );
        if stack_mem != libc::MAP_FAILED {
            let ss = libc::stack_t {
                ss_sp: stack_mem,
                ss_flags: 0,
                ss_size: ALT_STACK_BYTES,
            };
            let _ = libc::sigaltstack(&ss, std::ptr::null_mut());
        }

        let mut sa: libc::sigaction = std::mem::zeroed();
        sa.sa_sigaction = signal_handler as *const () as usize;
        libc::sigemptyset(&mut sa.sa_mask);
        sa.sa_flags = libc::SA_SIGINFO | libc::SA_ONSTACK | libc::SA_RESETHAND;

        for sig in [
            libc::SIGSEGV,
            libc::SIGBUS,
            libc::SIGABRT,
            libc::SIGILL,
            libc::SIGFPE,
        ] {
            let _ = libc::sigaction(sig, &sa, std::ptr::null_mut());
        }
    }
}

pub fn record_panic(detail: &str) {
    let text = format!("=== NATIVE PANIC ===\n{detail}\n\n");
    unsafe {
        for idx in 0..CRASH_PATH_COUNT {
            let raw = &CRASH_PATHS[idx];
            if let Some(nul) = raw.iter().position(|&b| b == 0) {
                if let Ok(path) = std::str::from_utf8(&raw[..nul]) {
                    if let Ok(mut file) = std::fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(path)
                    {
                        let _ = file.write_all(text.as_bytes());
                    }
                }
            }
        }
    }
}

unsafe fn write_all_raw(fd: libc::c_int, mut data: &[u8]) {
    while !data.is_empty() {
        let n = libc::write(fd, data.as_ptr().cast(), data.len());
        if n <= 0 {
            break;
        }
        data = &data[n as usize..];
    }
}

unsafe fn format_hex(mut value: u64, buf: &mut [u8; 18]) -> &[u8] {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    buf[0] = b'0';
    buf[1] = b'x';
    for i in 0..16 {
        buf[17 - i] = HEX[(value & 0xF) as usize];
        value >>= 4;
    }
    buf
}

unsafe fn format_dec(mut value: i32, buf: &mut [u8; 16]) -> &[u8] {
    let mut pos = buf.len();
    let neg = value < 0;
    let mut u = if neg {
        value.wrapping_neg() as u32
    } else {
        value as u32
    };
    if u == 0 {
        pos -= 1;
        buf[pos] = b'0';
    } else {
        while u > 0 {
            pos -= 1;
            buf[pos] = b'0' + (u % 10) as u8;
            u /= 10;
        }
    }
    if neg {
        pos -= 1;
        buf[pos] = b'-';
    }
    &buf[pos..]
}

#[cfg(target_arch = "aarch64")]
unsafe fn extract_regs(ucontext: *const libc::c_void) -> (u64, u64, u64) {
    if ucontext.is_null() {
        return (0, 0, 0);
    }
    let uc = &*(ucontext as *const libc::ucontext_t);
    let sp = uc.uc_mcontext.sp;
    let pc = uc.uc_mcontext.pc;
    let lr = uc.uc_mcontext.regs[30];
    (pc, lr, sp)
}

#[cfg(not(target_arch = "aarch64"))]
unsafe fn extract_regs(_ucontext: *const libc::c_void) -> (u64, u64, u64) {
    (0, 0, 0)
}

extern "C" fn signal_handler(
    sig: libc::c_int,
    info: *const libc::siginfo_t,
    ucontext: *const libc::c_void,
) {
    unsafe {
        let addr = if !info.is_null() {
            (*info).si_addr() as usize as u64
        } else {
            0
        };
        let (pc, lr, sp) = extract_regs(ucontext);

        let mut sig_buf = [0u8; 16];
        let mut hex_addr = [0u8; 18];
        let mut hex_pc = [0u8; 18];
        let mut hex_lr = [0u8; 18];
        let mut hex_sp = [0u8; 18];

        let sig_bytes = format_dec(sig, &mut sig_buf);
        let addr_bytes = format_hex(addr, &mut hex_addr);
        let pc_bytes = format_hex(pc, &mut hex_pc);
        let lr_bytes = format_hex(lr, &mut hex_lr);
        let sp_bytes = format_hex(sp, &mut hex_sp);

        for idx in 0..CRASH_PATH_COUNT {
            let raw_path = CRASH_PATHS[idx].as_ptr().cast::<libc::c_char>();
            if *raw_path == 0 {
                continue;
            }
            let fd = libc::open(
                raw_path,
                libc::O_WRONLY | libc::O_CREAT | libc::O_APPEND,
                0o644,
            );
            if fd >= 0 {
                write_all_raw(fd, b"=== FATAL SIGNAL ===\nsig=");
                write_all_raw(fd, sig_bytes);
                write_all_raw(fd, b" addr=");
                write_all_raw(fd, addr_bytes);
                write_all_raw(fd, b" pc=");
                write_all_raw(fd, pc_bytes);
                write_all_raw(fd, b" lr=");
                write_all_raw(fd, lr_bytes);
                write_all_raw(fd, b" sp=");
                write_all_raw(fd, sp_bytes);
                write_all_raw(fd, b"\n\n");
                libc::close(fd);
            }
        }
        libc::raise(sig);
    }
}
