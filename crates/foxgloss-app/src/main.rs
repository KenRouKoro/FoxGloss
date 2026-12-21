#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    use nsh_platform_windows::{AppOptions, AppSource, Root, run_app};
    struct Logger;
    impl log::Log for Logger {
        fn enabled(&self, meta: &log::Metadata<'_>) -> bool {
            meta.level() <= log::Level::Info
        }
        fn log(&self, r: &log::Record<'_>) {
            if self.enabled(r.metadata()) {
                nsh_platform_windows::debug_output(&format!(
                    "FoxGloss {} {}\n",
                    r.level(),
                    r.args()
                ));
            }
        }
        fn flush(&self) {}
    }
    log::set_logger(&Logger).expect("无法初始化日志");
    log::set_max_level(log::LevelFilter::Info);
    run_app(
        AppSource::Rust(Root::of::<foxgloss_app::App>()),
        AppOptions {
            app_id: "FoxGloss.Desktop".into(),
            title: "FoxGloss".into(),
            skip_taskbar: true,
            login_item: true,
            single_instance: true,
            ..Default::default()
        },
    )
}

#[cfg(not(windows))]
fn main() -> Result<(), &'static str> {
    Err("桌面采集需要 Windows 10 或更高版本")
}
