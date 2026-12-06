//! On-device ARM64 ROM recompiler targeting upstream fearkov/3dsrecomp ABI (no fastmem).

use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};

use jni::objects::{JClass, JObject, JObjectArray, JString, JValue};
use jni::sys::{jint, jstring};
use jni::JNIEnv;
use recomp3ds::build::Event;

const MEMORY_PER_BYTE: u64 = 600;
const RESERVE_BYTES: u64 = 768 * 1024 * 1024;

#[derive(Clone)]
enum ExecMode {
    DirectArg0(PathBuf),
    DirectPath(PathBuf),
    LinkerPath(PathBuf),
    LinkerSubcmd(PathBuf),
}

impl ExecMode {
    fn command(&self, tool_name: &str) -> Command {
        match self {
            ExecMode::DirectArg0(bin) => {
                let mut cmd = Command::new(bin);
                cmd.arg0(tool_name);
                cmd
            }
            ExecMode::DirectPath(path) => Command::new(path),
            ExecMode::LinkerPath(path) => {
                let mut cmd = Command::new("/system/bin/linker64");
                cmd.arg(path);
                cmd
            }
            ExecMode::LinkerSubcmd(bin) => {
                let mut cmd = Command::new("/system/bin/linker64");
                cmd.arg(bin).arg(tool_name);
                cmd
            }
        }
    }
}

fn jstr(env: JNIEnv<'_>, text: &str) -> jstring {
    env.new_string(text).map_or(std::ptr::null_mut(), JString::into_raw)
}

fn parse_mem_kib(meminfo: &str, key: &str) -> Option<u64> {
    let line = meminfo.lines().find(|line| line.starts_with(key))?;
    line.split_whitespace().nth(1)?.parse().ok()
}

fn spare_memory() -> Option<u64> {
    let info = std::fs::read_to_string("/proc/meminfo").ok()?;
    parse_mem_kib(&info, "MemAvailable:").map(|kib| kib * 1024)
}

#[no_mangle]
extern "system" fn Java_io_github_zakuro_android_Builder_nativeJudge(
    env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jstring {
    let cpuinfo = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    let meminfo = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let cores = cpuinfo
        .lines()
        .filter(|line| line.starts_with("processor"))
        .count()
        .max(1);
    let total_mib = parse_mem_kib(&meminfo, "MemTotal:").unwrap_or(0) / 1024;
    let (tier, jobs, why) = if total_mib > 0 && total_mib < 3072 {
        (
            "blocked",
            1usize,
            format!("Device reports {total_mib} MiB RAM (at least 3072 MiB recommended for on-device builds)."),
        )
    } else if total_mib > 0 && total_mib < 6144 {
        (
            "warned",
            cores.clamp(1, 2),
            format!("Device reports {total_mib} MiB RAM and {cores} CPU cores; building with reduced parallelism."),
        )
    } else {
        (
            "fine",
            cores.clamp(2, 4),
            format!("Device reports {total_mib} MiB RAM and {cores} CPU cores."),
        )
    };
    jstr(env, &format!("{tier}\n{jobs}\n{why}"))
}

fn probe_llvm(llvm_bin: &Path, work_dir: &Path) -> Result<(ExecMode, ExecMode), String> {
    let bin_dir = work_dir.join("bin");
    let _ = std::fs::create_dir_all(&bin_dir);
    let clang_link = bin_dir.join("clang");
    let lld_link = bin_dir.join("ld.lld");
    let _ = std::fs::remove_file(&clang_link);
    let _ = std::fs::remove_file(&lld_link);
    let symlinks_ok = std::os::unix::fs::symlink(llvm_bin, &clang_link).is_ok()
        && std::os::unix::fs::symlink(llvm_bin, &lld_link).is_ok();

    let mut candidates: Vec<(ExecMode, ExecMode, &str)> = vec![
        (
            ExecMode::DirectArg0(llvm_bin.to_path_buf()),
            ExecMode::DirectArg0(llvm_bin.to_path_buf()),
            "direct-arg0",
        ),
    ];
    if symlinks_ok {
        candidates.push((
            ExecMode::DirectPath(clang_link.clone()),
            ExecMode::DirectPath(lld_link.clone()),
            "direct-symlink",
        ));
        candidates.push((
            ExecMode::LinkerPath(clang_link),
            ExecMode::LinkerPath(lld_link),
            "linker64-symlink",
        ));
    }
    candidates.push((
        ExecMode::LinkerSubcmd(llvm_bin.to_path_buf()),
        ExecMode::LinkerSubcmd(llvm_bin.to_path_buf()),
        "linker64-subcmd",
    ));

    let mut errors = Vec::new();
    for (clang_mode, lld_mode, label) in candidates {
        let mut cmd = clang_mode.command("clang");
        cmd.arg("--version");
        match cmd.output() {
            Ok(out) if out.status.success() => return Ok((clang_mode, lld_mode)),
            Ok(out) => {
                let err = String::from_utf8_lossy(&out.stderr);
                errors.push(format!("{label}: exit {} ({})", out.status, err.trim()));
            }
            Err(e) => errors.push(format!("{label}: {e}")),
        }
    }
    Err(format!(
        "Unable to execute bundled ARM64 LLVM ({}): {}",
        llvm_bin.display(),
        errors.join("; ")
    ))
}

fn load_optional_mods(rom: &Path, mods_data_dir: &str) -> Result<(Option<Vec<u8>>, Option<Vec<u8>>), String> {
    if mods_data_dir.is_empty() {
        return Ok((None, None));
    }
    let data = Path::new(mods_data_dir);
    if !data.is_dir() {
        return Ok((None, None));
    }
    let mut title = zakuro_fs::Title::load(rom).map_err(|e| e.to_string())?;
    let exheader = zakuro_core::mods::exheader(&title, data).map(|(bytes, _)| bytes);
    zakuro_core::mods::lay(&mut title, Some(data));
    let (code, modded) = zakuro_core::mods::code(&title, Some(data)).map_err(|e| e.to_string())?;
    if !modded {
        return Ok((None, None));
    }
    Ok((Some(code), exheader))
}

fn write_freestanding_rt(gen_dir: &Path) -> Result<String, String> {
    let name = "eclipse_rt.c";
    let body = r#"#include <stddef.h>
__attribute__((visibility("hidden"))) void *memcpy(void *dst, const void *src, size_t n) {
    unsigned char *d = (unsigned char *)dst;
    const unsigned char *s = (const unsigned char *)src;
    for (size_t i = 0; i < n; i++) d[i] = s[i];
    return dst;
}
__attribute__((visibility("hidden"))) void *memmove(void *dst, const void *src, size_t n) {
    unsigned char *d = (unsigned char *)dst;
    const unsigned char *s = (const unsigned char *)src;
    if (d < s) {
        for (size_t i = 0; i < n; i++) d[i] = s[i];
    } else if (d > s) {
        for (size_t i = n; i > 0; i--) d[i - 1] = s[i - 1];
    }
    return dst;
}
__attribute__((visibility("hidden"))) void *memset(void *dst, int c, size_t n) {
    unsigned char *d = (unsigned char *)dst;
    unsigned char v = (unsigned char)c;
    for (size_t i = 0; i < n; i++) d[i] = v;
    return dst;
}
__attribute__((visibility("hidden"))) int memcmp(const void *a, const void *b, size_t n) {
    const unsigned char *p = (const unsigned char *)a;
    const unsigned char *q = (const unsigned char *)b;
    for (size_t i = 0; i < n; i++) {
        if (p[i] != q[i]) return (int)p[i] - (int)q[i];
    }
    return 0;
}
"#;
    std::fs::write(gen_dir.join(name), body.as_bytes())
        .map_err(|e| format!("Failed writing {name}: {e}"))?;
    Ok(name.to_owned())
}

#[no_mangle]
extern "system" fn Java_io_github_zakuro_android_Builder_nativeBuild<'a>(
    mut env: JNIEnv<'a>,
    _class: JClass<'a>,
    paths: JObjectArray<'a>,
    jobs: jint,
    listener: JObject<'a>,
) -> jstring {
    let outcome = (|| -> Result<(), String> {
        let mut path_arg = |i: i32| -> Result<String, String> {
            let item = env
                .get_object_array_element(&paths, i)
                .map_err(|e| e.to_string())?;
            env.get_string(&JString::from(item))
                .map(String::from)
                .map_err(|e| e.to_string())
        };
        let [rom_path, work_dir, out_so_path, llvm_bin_path, include_dir, mods_data_dir] = [
            path_arg(0)?,
            path_arg(1)?,
            path_arg(2)?,
            path_arg(3)?,
            path_arg(4)?,
            path_arg(5)?,
        ];

        let work = Path::new(&work_dir);
        let tmp_dir = work.join("tmp");
        let gen_dir = work.join("gen");
        std::fs::create_dir_all(&tmp_dir)
            .map_err(|e| format!("Cannot create {}: {e}", tmp_dir.display()))?;
        std::fs::create_dir_all(&gen_dir)
            .map_err(|e| format!("Cannot create {}: {e}", gen_dir.display()))?;
        std::env::set_var("TMPDIR", &tmp_dir);

        let vm = env.get_java_vm().map_err(|e| e.to_string())?;
        let listener_ref = env.new_global_ref(&listener).map_err(|e| e.to_string())?;

        let tell = |line: String| {
            if let Ok(mut env) = vm.attach_current_thread() {
                if let Ok(line) = env.new_string(line) {
                    let _ = env.call_method(
                        listener_ref.as_obj(),
                        "note",
                        "(Ljava/lang/String;)V",
                        &[JValue::Object(&line)],
                    );
                }
            }
        };
        let is_cancelled = || -> bool {
            let Ok(mut env) = vm.attach_current_thread() else {
                return false;
            };
            env.call_method(listener_ref.as_obj(), "isCancelled", "()Z", &[])
                .and_then(|v| v.z())
                .unwrap_or(false)
        };
        let report_compiled = |done: usize, total: usize| {
            if let Ok(mut env) = vm.attach_current_thread() {
                let _ = env.call_method(
                    listener_ref.as_obj(),
                    "compiled",
                    "(II)V",
                    &[JValue::Int(done as i32), JValue::Int(total as i32)],
                );
            }
        };

        let (clang_mode, lld_mode) = probe_llvm(Path::new(&llvm_bin_path), work)?;
        tell("== Inspecting ROM & generating C sources".to_owned());

        let rom = Path::new(&rom_path);
        let (mod_code, mod_exheader) = load_optional_mods(rom, &mods_data_dir)?;
        let mods = recomp3ds::Mods {
            code: mod_code.as_deref(),
            exheader: mod_exheader.as_deref(),
            romfs: None,
        };
        let events = |event: Event| match event {
            Event::Generated { files, bytes, .. } => {
                tell(format!("Generated {files} files ({} MiB C)", bytes >> 20));
            }
            Event::Note(note) => tell(note),
            _ => {}
        };
        let mut generated =
            recomp3ds::build::generate(rom, |_| gen_dir.clone(), None, mods, &events)?;
        if is_cancelled() {
            return Err("Build cancelled".to_owned());
        }
        generated.sources.push(write_freestanding_rt(&gen_dir)?);

        tell("== Compiling ARM64 object files (ABI 8, no fastmem)".to_owned());
        let sources = &generated.sources;
        let workers = (jobs as usize).clamp(1, 4);
        let budget = spare_memory().map(|spare| spare.saturating_sub(RESERVE_BYTES));
        let needs: Vec<u64> = sources
            .iter()
            .map(|src| {
                std::fs::metadata(gen_dir.join(src)).map_or(0, |m| m.len()) * MEMORY_PER_BYTE
            })
            .collect();
        let mut order: Vec<usize> = (0..sources.len()).collect();
        order.sort_by_key(|&i| std::cmp::Reverse(needs[i]));

        let state = Mutex::new((0usize, 0u64, 0usize));
        let freed = Condvar::new();
        let done = AtomicUsize::new(0);
        let stopped = AtomicBool::new(false);
        let failures = Mutex::new(Vec::new());

        std::thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(|| loop {
                    let index = {
                        let mut guard = state.lock().unwrap();
                        loop {
                            let (next, using, running) = *guard;
                            if stopped.load(Ordering::Relaxed) || next == order.len() {
                                break None;
                            }
                            let idx = order[next];
                            if running == 0 || budget.is_none_or(|b| using + needs[idx] <= b) {
                                *guard = (next + 1, using + needs[idx], running + 1);
                                break Some(idx);
                            }
                            guard = freed.wait(guard).unwrap();
                        }
                    };
                    let Some(idx) = index else { break };
                    let src = &sources[idx];
                    let src_path = gen_dir.join(src);
                    let obj_path = src_path.with_extension("o");

                    let mut cmd = clang_mode.command("clang");
                    // SAFETY: setpriority is async-signal-safe between fork and exec.
                    unsafe {
                        cmd.pre_exec(|| {
                            libc::setpriority(libc::PRIO_PROCESS, 0, 10);
                            Ok(())
                        });
                    }
                    cmd.args([
                        "--target=aarch64-linux-android30",
                        "-O2",
                        "-ffp-contract=off",
                        "-fno-math-errno",
                        "-w",
                        "-fno-stack-protector",
                        "-mno-outline-atomics",
                        "-ffreestanding",
                        "-nostdlibinc",
                        "-isystem",
                        &include_dir,
                        "-fPIC",
                        "-fvisibility=hidden",
                        "-I",
                    ])
                    .arg(&gen_dir)
                    .arg("-c")
                    .arg(&src_path)
                    .arg("-o")
                    .arg(&obj_path)
                    .stdout(Stdio::null());

                    match cmd.output() {
                        Ok(out) if out.status.success() => {}
                        Ok(out) => {
                            let stderr = String::from_utf8_lossy(&out.stderr);
                            let snippet: String = stderr.trim().chars().take(1200).collect();
                            tell(format!("clang failed on {src} ({}): {snippet}", out.status));
                            failures.lock().unwrap().push(src.clone());
                        }
                        Err(err) => {
                            tell(format!("clang spawn failed on {src}: {err}"));
                            failures.lock().unwrap().push(src.clone());
                        }
                    }

                    let count = done.fetch_add(1, Ordering::Relaxed) + 1;
                    report_compiled(count, sources.len());
                    if is_cancelled() {
                        stopped.store(true, Ordering::Relaxed);
                    }

                    let mut guard = state.lock().unwrap();
                    guard.1 = guard.1.saturating_sub(needs[idx]);
                    guard.2 -= 1;
                    freed.notify_all();
                });
            }
        });

        if is_cancelled() || stopped.into_inner() {
            return Err("Build cancelled".to_owned());
        }
        let failures = failures.into_inner().unwrap();
        if !failures.is_empty() {
            return Err(format!(
                "{} source file(s) failed to compile: {}",
                failures.len(),
                failures.join(", ")
            ));
        }

        tell("== Linking title.so".to_owned());
        let out_so_abs = std::path::absolute(Path::new(&out_so_path))
            .map_err(|e| format!("Invalid output path: {e}"))?;
        if let Some(parent) = out_so_abs.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Cannot create {}: {e}", parent.display()))?;
        }

        let rel_objs: Vec<PathBuf> = sources
            .iter()
            .map(|src| PathBuf::from(src).with_extension("o"))
            .collect();
        let mut link_cmd = lld_mode.command("ld.lld");
        link_cmd
            .current_dir(&gen_dir)
            .args([
                "-shared",
                "--eh-frame-hdr",
                "-z",
                "max-page-size=16384",
                "--no-undefined",
                "--hash-style=gnu",
                "-o",
            ])
            .arg(&out_so_abs)
            .args(&rel_objs)
            .stdout(Stdio::null());

        let link_out = link_cmd
            .output()
            .map_err(|e| format!("Failed launching ld.lld: {e}"))?;
        if !link_out.status.success() {
            let stderr = String::from_utf8_lossy(&link_out.stderr);
            let tail: String = stderr
                .trim()
                .chars()
                .rev()
                .take(2000)
                .collect::<String>()
                .chars()
                .rev()
                .collect();
            tell(format!("ld.lld failed ({}): {tail}", link_out.status));
            return Err(format!("Linking title.so failed ({}): {tail}", link_out.status));
        }

        Ok(())
    })();

    match outcome {
        Ok(()) => std::ptr::null_mut(),
        Err(error) => jstr(env, &error),
    }
}
