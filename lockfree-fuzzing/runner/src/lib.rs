use std::process::{ExitStatus, Stdio};

use clap::Parser;
use lockfree_fuzzing_core::seed::Seed;
use tokio::{
    io::AsyncWriteExt,
    process::{Child, Command},
    signal::ctrl_c,
};

use anyhow::{Context, Result, bail};

#[derive(Debug, Clone, Parser)]
pub struct Cli {
    #[clap(short = 's', long)]
    first_seed: Option<Seed>,
    #[clap(short, long)]
    target: String,
    #[clap(long)]
    no_miri: bool,
    #[clap(short = 'n', long)]
    count: Option<usize>,
}

impl Cli {
    pub async fn run(self) -> Result<()> {
        let build_status = Command::new("cargo")
            .arg("build")
            .arg("-p")
            .arg("lockfree-fuzzing-targets")
            .status()
            .await
            .context("failed to run build")?;
        if !build_status.success() {
            bail!("cargo build failed")
        }

        let mut seed = self
            .first_seed
            .map_or_else(Seed::from_sys, Ok)
            .context("failed to initialize first seed")?;

        let mut attempt = 0;
        while self.count.is_none_or(|count| count > attempt) {
            println!("Attempt: {attempt}");
            println!("Seed: {seed}");
            println!("Running target...");
            println!();

            self.dispatch_target(seed.as_bytes()).await?;

            println!();
            println!("OK.");
            println!();
            println!("---- ---- ---- ---- || ---- ---- ---- ---- ");
            println!();

            seed = seed.next();
            attempt += 1;
        }

        Ok(())
    }

    async fn dispatch_target(&self, input: &[u8]) -> Result<()> {
        let mut cmd = Command::new("cargo");
        if !self.no_miri {
            cmd.arg("miri");
        }
        cmd.arg("run")
            .arg("-p")
            .arg("lockfree-fuzzing-targets")
            .arg("--bin")
            .arg(&self.target)
            .stdin(Stdio::piped())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit());

        let mut child = cmd.spawn().context("failed to spawn miri")?;

        let mut stdin = child.stdin.take().context("stdin pipe required")?;
        stdin.write_all(input).await.context("failed to write target input")?;
        drop(stdin);

        let mut exit = CancellableExit::pending();
        let mut exit_attempts = 5;
        while exit_attempts > 0 {
            exit.wait_once(&mut child).await?;
            if exit.cancelled {
                break;
            }
            if exit.status.is_some() {
                break;
            }
            exit_attempts -= 1;
        }

        if let Some(status) = exit.status
            && !status.success()
        {
            eprintln!("Child application exited with status {status}");
            bail!("Child exited with error")
        }

        if exit.cancelled {
            bail!("Cancelled")
        }

        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CancellableExit {
    pub cancelled: bool,
    pub status: Option<ExitStatus>,
}

impl CancellableExit {
    pub fn pending() -> Self {
        Self { cancelled: false, status: None }
    }

    pub async fn wait_once(&mut self, cmd: &mut Child) -> Result<()> {
        tokio::select! {
            _ = ctrl_c() => self.cancelled = true,
            result = cmd.wait() => {
                let status =
                    result.context("Failed to read child status")?;
                self.status = Some(status)
            },
        }
        Ok(())
    }
}
