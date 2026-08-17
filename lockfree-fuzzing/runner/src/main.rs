use anyhow::Result;
use clap::Parser;
use lockfree_fuzzing_runner::Cli;

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    cli.run().await
}
