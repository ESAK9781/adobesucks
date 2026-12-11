use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(name = "unbindpdf", about = "Lightweight Rust GPUI PDF Editor & Adobe-Restriction Destroyer")]
pub struct Cli {
    /// Files to open in the GUI (when no subcommand is given)
    pub files: Vec<PathBuf>,

    /// Launch GUI in background without stealing focus (macOS)
    #[arg(long)]
    pub background: bool,

    /// Capture a screenshot of the GUI window to this PNG path and exit
    #[arg(long)]
    pub screenshot: Option<PathBuf>,

    /// Delay in ms before capturing screenshot
    #[arg(long, default_value_t = 900)]
    pub screenshot_delay_ms: u64,

    #[command(subcommand)]
    pub command: Option<Commands>,
}

#[derive(Subcommand, Debug)]
pub enum Commands {
    /// Inspect PDF metadata, security locks, XFA, portfolio, forms, and signatures
    Info { input: PathBuf },
}

pub fn run_command(cmd: Commands) -> anyhow::Result<()> {
    match cmd {
        Commands::Info { input } => {
            let doc = pdf_engine::PdfDocument::open(&input)?;
            println!("Pages: {}", doc.page_count());
        }
    }
    Ok(())
}
