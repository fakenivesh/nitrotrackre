#[cfg(target_os = "linux")]
#[path = "platform/linux.rs"]
mod platform;

#[cfg(target_os = "android")]
#[path = "platform/android.rs"]
mod platform;

#[cfg(not(any(target_os = "linux", target_os = "android")))]
compile_error!("The UI currently supports Linux and Android targets.");

fn main() -> std::io::Result<()> {
    platform::run()
}
