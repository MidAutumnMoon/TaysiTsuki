use std::env;
use std::io::Write as _;
use std::process::Command;
use std::process::Stdio;

use anyhow::Context as _;
use anyhow::ensure;
use tracing::debug;

const CFG_CURL: Option<&str> = option_env!("CFG_CURL");
const CONNECT_TIMEOUT_SECONDS: &str = "30";
const REQUEST_TIMEOUT_SECONDS: &str = "900";
const PARALLEL_HEAD_TIMEOUT_SECONDS: &str = "60";
const STATUS_LINE_FORMAT: &str = "%{urlnum} %{http_code}\\n";

pub fn get(url: &str) -> anyhow::Result<Vec<u8>> {
    let mut command = curl_command(REQUEST_TIMEOUT_SECONDS);
    command.args(["--fail", "--"]).arg(url);
    run(command, url, None)
}

pub fn get_github(url: &str) -> anyhow::Result<Vec<u8>> {
    let mut command = curl_command(REQUEST_TIMEOUT_SECONDS);
    command.args([
        "--header",
        "Accept: application/vnd.github+json",
        "--header",
        "X-GitHub-Api-Version: 2022-11-28",
        "--header",
        "User-Agent: TaysiTsuki-nix-herder",
        "--header",
        "@-",
        "--fail",
        "--",
    ]);
    command.arg(url);
    let github_token = env::var("GITHUB_TOKEN").ok();
    let token = github_token
        .as_deref()
        .map(str::trim)
        .filter(|token| !token.is_empty());
    if let Some(token) = token {
        ensure!(
            !token.contains('\r') && !token.contains('\n'),
            "GITHUB_TOKEN must not contain line breaks"
        );
    }
    let authorization_header =
        token.map(|token| format!("Authorization: Bearer {token}\n"));
    run(command, url, authorization_header.as_deref())
}

pub fn head(url: &str) -> anyhow::Result<()> {
    let mut command = curl_command(REQUEST_TIMEOUT_SECONDS);
    command
        .args(["--fail", "--head", "--output", "/dev/null", "--"])
        .arg(url);
    run(command, url, None)?;
    Ok(())
}

pub fn parallel_head_status(
    urls: &[String],
    max_parallel: usize,
) -> anyhow::Result<Vec<u16>> {
    if urls.is_empty() {
        return Ok(Vec::new());
    }
    let mut command = curl_command(PARALLEL_HEAD_TIMEOUT_SECONDS);
    command
        .args(["--parallel", "--parallel-max"])
        .arg(max_parallel.max(1).to_string())
        .args(["--head", "--write-out", STATUS_LINE_FORMAT]);
    for url in urls {
        command.args(["--output", "/dev/null", "--url"]).arg(url);
    }
    let stdout = run(command, "parallel HEAD batch", None)?;
    let write_out = String::from_utf8(stdout)
        .context("curl parallel HEAD output was not valid UTF-8")?;
    parse_parallel_head_output(&write_out, urls.len())
}

fn parse_parallel_head_output(
    write_out: &str,
    expected_count: usize,
) -> anyhow::Result<Vec<u16>> {
    let mut statuses = vec![None; expected_count];
    for line in write_out.lines() {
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

fn curl_command(max_time_seconds: &str) -> Command {
    let mut command = Command::new(CFG_CURL.unwrap_or("curl"));
    command.args([
        "--silent",
        "--show-error",
        "--location",
        "--connect-timeout",
        CONNECT_TIMEOUT_SECONDS,
        "--max-time",
        max_time_seconds,
    ]);
    command
}

fn run(
    mut command: Command,
    label: &str,
    stdin_content: Option<&str>,
) -> anyhow::Result<Vec<u8>> {
    command.stdin(if stdin_content.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    });
    debug!(?command, label, "Run curl");
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .with_context(|| format!("Failed to spawn curl for {label}"))?;
    if let Some(stdin_content) = stdin_content {
        child
            .stdin
            .take()
            .context("curl stdin pipe was unexpectedly absent")?
            .write_all(stdin_content.as_bytes())
            .with_context(|| {
                format!("Failed to write curl input for {label}")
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
