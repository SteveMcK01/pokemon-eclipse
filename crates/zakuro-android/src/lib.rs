//! NativeActivity frontend. Java owns import and launch; this crate owns the runtime.
#[cfg(target_os = "android")]
mod audio;
// The desktop frontend's managed queue and time stretcher, shared by path (no cpal in it).
#[cfg(any(target_os = "android", test))]
#[allow(dead_code)] // hold and clear are the desktop's
#[path = "../../zakuro/src/audio/queue.rs"]
mod audio_queue;
#[cfg(target_os = "android")]
mod bridge;
#[cfg(target_os = "android")]
mod builder;
#[cfg(target_os = "android")]
mod crash;
#[cfg(any(target_os = "android", test))]
mod driver;
#[cfg(any(target_os = "android", test))]
mod geometry;
#[cfg(any(target_os = "android", test))]
mod input;
#[cfg(target_os = "android")]
mod platform;
#[cfg(any(target_os = "android", test))]
mod pacing;
#[cfg(any(target_os = "android", test))]
mod presentation;
#[cfg(any(target_os = "android", test))]
mod addons;
#[cfg(any(target_os = "android", test))]
mod camera;
#[cfg(any(target_os = "android", test))]
mod room;
#[cfg(target_os = "android")]
mod runtime;
#[cfg(any(target_os = "android", test))]
mod shot;
#[cfg(target_os = "android")]
mod sensors;
pub mod settings;
#[cfg(any(target_os = "android", test))]
mod storage;
mod transform;

#[cfg(target_os = "android")]
#[no_mangle]
pub fn android_main(app: android_activity::AndroidApp) {
    crash::install(
        app.external_data_path().as_deref(),
        app.internal_data_path().as_deref(),
    );
    platform::init_log();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| runtime::run(&app)));
    match result {
        Ok(Ok(())) => {}
        Ok(Err(error)) => {
            crash::record_panic(&error);
            if platform::report_error(&app, &error) {
                platform::wait_for_destroy(&app);
                return;
            }
        }
        Err(payload) => {
            let detail = payload
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| payload.downcast_ref::<&str>().copied())
                .unwrap_or("unknown native panic");
            crash::record_panic(detail);
            if platform::report_error(&app, &format!("The native runtime stopped: {detail}")) {
                platform::wait_for_destroy(&app);
                return;
            }
        }
    }
    platform::finish(&app);
}
