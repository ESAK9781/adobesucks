mod cli;
mod explorer;

use clap::Parser;

fn main() -> anyhow::Result<()> {
    env_logger::init();
    let args = cli::Cli::parse();

    if let Some(cmd) = args.command {
        return cli::run_command(cmd);
    }

    let opts = pdf_ui::LaunchOptions {
        files: args.files,
        background: args.background,
        screenshot_path: args.screenshot,
        screenshot_delay_ms: args.screenshot_delay_ms,
        window_width: args.window_size.map(|s| s.0),
        window_height: args.window_size.map(|s| s.1),
    };

    pdf_ui::run_app(opts)
}
