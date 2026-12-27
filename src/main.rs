#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() -> iced::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        bkmrk::run()
    } else {
        std::process::exit(bkmrk::cli::run(args));
    }
}
