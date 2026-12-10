use std::path::Path;
use std::process::Command;

use anyhow::Context as _;
use anyhow::Result;
use anyhow::ensure;
use tracing::debug;

const CFG_CURL: Option<&str> = option_env!("CFG_CURL");

pub fn get(url: &str) -> Result<Vec<u8>> {
    let mut command = base_command();
    command.arg("--").arg(url);
    run(&mut command, url)
}

pub fn download(url: &str, destination: &Path) -> Result<()> {
    let mut command = base_command();
    command.arg("--output").arg(destination).arg("--").arg(url);
    run(&mut command, url)?;
    Ok(())
}

pub fn head(url: &str) -> Result<()> {
    let mut command = base_command();
    command.arg("--head").arg("--").arg(url);
    run(&mut command, url)?;
    Ok(())
}

fn base_command() -> Command {
    let mut command = Command::new(CFG_CURL.unwrap_or("curl"));
    command.args([
        "--fail",
        "--silent",
        "--show-error",
        "--location",
        "--connect-timeout",
        "30",
        "--max-time",
        "900",
    ]);
    command
}

fn run(command: &mut Command, url: &str) -> Result<Vec<u8>> {
    debug!(?command, "Run curl");
    let output = command
        .output()
        .with_context(|| format!("Failed to run curl for {url}"))?;
    ensure!(
        output.status.success(),
        "curl failed for {url} ({}):\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(output.stdout)
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "Tests")]
mod tests {
    use std::fs;
    use std::io::Write as _;

    use tempfile::NamedTempFile;
    use tempfile::tempdir;

    use super::download;
    use super::get;
    use super::head;

    #[test]
    fn get_head_and_download_work_on_file_urls() {
        let mut source = NamedTempFile::new().unwrap();
        let payload = b"hello pkg-updater via curl\n";
        source.write_all(payload).unwrap();
        source.flush().unwrap();

        let url = format!("file://{}", source.path().display());
        assert_eq!(get(&url).unwrap(), payload);
        head(&url).unwrap();

        let destination_dir = tempdir().unwrap();
        let destination = destination_dir.path().join("downloaded.bin");
        download(&url, &destination).unwrap();
        assert_eq!(fs::read(&destination).unwrap(), payload);

        let missing = format!(
            "file://{}/missing-file",
            destination_dir.path().display()
        );
        get(&missing).unwrap_err();
        head(&missing).unwrap_err();
    }
}
