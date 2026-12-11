mod cli;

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
        window_width: None,
        window_height: None,
    };

    pdf_ui::run_app(opts)
}
