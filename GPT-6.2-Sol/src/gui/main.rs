#[cfg(target_os = "linux")]
mod desktop;
#[cfg(target_os = "linux")]
mod views;
#[cfg(target_os = "linux")]
mod widgets;

fn main() -> std::process::ExitCode {
    #[cfg(target_os = "linux")]
    return desktop::run();
    #[cfg(not(target_os = "linux"))]
    {
        eprintln!("FOX SPACE GUI доступна только в Linux");
        std::process::ExitCode::FAILURE
    }
}
