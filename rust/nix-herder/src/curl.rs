use std::env;
use std::fmt::Write as _;
use std::io::Write as _;
use std::process::Command;
use std::process::Stdio;

use anyhow::Context as _;
use anyhow::Result;
use anyhow::ensure;
use tracing::debug;

const CFG_CURL: Option<&str> = option_env!("CFG_CURL");
const CONNECT_TIMEOUT_SECONDS: &str = "30";
const REQUEST_TIMEOUT_SECONDS: &str = "900";
const PARALLEL_HEAD_TIMEOUT_SECONDS: &str = "60";

pub fn get(url: &str) -> Result<Vec<u8>> {
    let mut command = base_command();
    command.arg("--").arg(url);
    run(&mut command, url, None)
}

pub fn get_github(url: &str) -> Result<Vec<u8>> {
    let mut command = base_command();
    command.args([
        "--header",
        "Accept: application/vnd.github+json",
        "--header",
        "X-GitHub-Api-Version: 2022-11-28",
        "--header",
        "User-Agent: TaysiTsuki-nix-herder",
    ]);
    let token = env::var("GITHUB_TOKEN")
        .ok()
        .filter(|value| !value.trim().is_empty());
    let config = token.as_deref().map(|token| {
        command.args(["--config", "-"]);
        format!(
            "header = \"Authorization: Bearer {}\"\n",
            escape_config(token)
        )
    });
    command.arg("--").arg(url);
    run(&mut command, url, config.as_deref())
}

pub fn head(url: &str) -> Result<()> {
    let mut command = base_command();
    command.arg("--head").arg("--").arg(url);
    run(&mut command, url, None)?;
    Ok(())
}

pub fn parallel_head_status(
    urls: &[String],
    max_parallel: usize,
) -> Result<Vec<u16>> {
    if urls.is_empty() {
        return Ok(Vec::new());
    }
    let config = build_parallel_head_config(urls);
    let mut command = Command::new(CFG_CURL.unwrap_or("curl"));
    command
        .args([
            "--silent",
            "--show-error",
            "--location",
            "--parallel",
            "--parallel-max",
        ])
        .arg(max_parallel.max(1).to_string())
        .args([
            "--connect-timeout",
            CONNECT_TIMEOUT_SECONDS,
            "--max-time",
            PARALLEL_HEAD_TIMEOUT_SECONDS,
            "--config",
            "-",
        ]);
    let stdout = run(&mut command, "parallel HEAD batch", Some(&config))?;
    let text = String::from_utf8(stdout)
        .context("curl parallel HEAD output was not valid UTF-8")?;
    parse_parallel_head_output(&text, urls.len())
}

fn build_parallel_head_config(urls: &[String]) -> String {
    let mut config = String::new();
    for (index, url) in urls.iter().enumerate() {
        if index > 0 {
            config.push_str("next\n");
        }
        let escaped = escape_config(url);
        writeln!(config, "url = \"{escaped}\"").unwrap_or_default();
        config.push_str("head\n");
        config.push_str("output = \"/dev/null\"\n");
        writeln!(config, "write-out = \"{index} %{{http_code}}\\n\"")
            .unwrap_or_default();
    }
    config
}

fn parse_parallel_head_output(
    raw: &str,
    expected_count: usize,
) -> Result<Vec<u16>> {
    let mut statuses = vec![None; expected_count];
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let (index_text, status_text) =
            trimmed.split_once(' ').with_context(|| {
                format!("Malformed curl write-out line: {trimmed:?}")
            })?;
        let index: usize = index_text.parse().with_context(|| {
            format!("Invalid index in curl write-out line: {trimmed:?}")
        })?;
        let status: u16 = status_text.parse().with_context(|| {
            format!(
                "Invalid HTTP status in curl write-out line: {trimmed:?}"
            )
        })?;
        let slot = statuses.get_mut(index).with_context(|| {
            format!("Out-of-range index {index} in curl write-out")
        })?;
        *slot = Some(status);
    }
    statuses
        .into_iter()
        .enumerate()
        .map(|(index, status)| {
            status.with_context(|| {
                format!("Missing HTTP status for request index {index}")
            })
        })
        .collect()
}

fn escape_config(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

fn base_command() -> Command {
    let mut command = Command::new(CFG_CURL.unwrap_or("curl"));
    command.args([
        "--fail",
        "--silent",
        "--show-error",
        "--location",
        "--connect-timeout",
        CONNECT_TIMEOUT_SECONDS,
        "--max-time",
        REQUEST_TIMEOUT_SECONDS,
    ]);
    command
}

fn run(
    command: &mut Command,
    label: &str,
    stdin: Option<&str>,
) -> Result<Vec<u8>> {
    debug!(?command, label, "Run curl");
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    if stdin.is_some() {
        command.stdin(Stdio::piped());
    } else {
        command.stdin(Stdio::null());
    }
    let mut child = command
        .spawn()
        .with_context(|| format!("Failed to spawn curl for {label}"))?;
    if let Some(input) = stdin {
        let mut child_stdin = child
            .stdin
            .take()
            .context("curl stdin pipe was unexpectedly absent")?;
        child_stdin.write_all(input.as_bytes()).with_context(|| {
            format!("Failed to write curl config for {label}")
        })?;
    }
    let output = child
        .wait_with_output()
        .with_context(|| format!("Failed to wait for curl ({label})"))?;
    ensure!(
        output.status.success(),
        "curl failed for {label} ({}):\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(output.stdout)
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "Tests")]
mod tests {
    use std::io::Write as _;

    use tempfile::NamedTempFile;
    use tempfile::tempdir;

    use super::get;
    use super::head;
    use super::parallel_head_status;

    #[test]
    fn get_and_head_work_on_file_urls() {
        let mut source = NamedTempFile::new().unwrap();
        let payload = b"hello nix-herder via curl\n";
        source.write_all(payload).unwrap();
        source.flush().unwrap();

        let url = format!("file://{}", source.path().display());
        assert_eq!(get(&url).unwrap(), payload);
        head(&url).unwrap();
        assert_eq!(
            parallel_head_status(&[url.clone(), url], 2).unwrap(),
            [0, 0]
        );

        let destination_dir = tempdir().unwrap();
        let missing = format!(
            "file://{}/missing-file",
            destination_dir.path().display()
        );
        get(&missing).unwrap_err();
        head(&missing).unwrap_err();
    }
}
