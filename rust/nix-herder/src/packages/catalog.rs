use anyhow::ensure;

use super::cachyos;
use super::firefox;
use crate::github;
use crate::registry::BuildCost;
use crate::registry::Registry;

pub fn registry() -> Registry {
    let mut registry = Registry::default();

    // Custom updaters
    cachyos::register(&mut registry);
    firefox::register(&mut registry);

    // GitHub binary releases
    adblocklist(&mut registry);
    folia_major(&mut registry);
    kache(&mut registry);
    metacubexd(&mut registry);
    monaspace(&mut registry);
    monstar(&mut registry);
    peerbanhelper(&mut registry);
    rust_analyzer(&mut registry);
    rust_glancer(&mut registry);
    sing_box(&mut registry);
    sonora(&mut registry);
    xkcd_script(&mut registry);
    zed(&mut registry);

    // GitHub tagged source builds
    caddy(&mut registry);
    dnscrypt(&mut registry);
    hysteria(&mut registry);
    magpie(&mut registry);
    nushell(&mut registry);
    pi_powerline_footer(&mut registry);
    pi_subagents_lite(&mut registry);
    playwright_cli(&mut registry);
    shadowsocks(&mut registry);
    sillytavern(&mut registry);

    // GitHub HEAD commit builds
    cryslen(&mut registry);
    inori(&mut registry);
    sillytavern_token_estimate(&mut registry);

    // CI-only builds
    ci_only(&mut registry);

    registry
}

// --- GitHub binary releases ---

fn adblocklist(registry: &mut Registry) {
    registry.build("tsuki.adblocklist", BuildCost::Trivial);
    registry.update("adblocklist", |update| {
        let release = github::latest_release(
            "MidAutumnMoon",
            "combined-anti-ad-dns-blocklist",
        )?;
        let version = release.tag.as_str();
        if let Some(outcome) = update.check_version(version) {
            return Ok(outcome);
        }
        let asset = release.asset("assets.tar.zst")?;
        let pin = update.pin_asset(version, asset)?;
        Ok(update.write_pin(pin, Some(&release.html_url)))
    });
}

fn folia_major(registry: &mut Registry) {
    registry.build("tsuki.folia-major", BuildCost::Trivial);
    registry.update("folia-major", |update| {
        let release =
            github::latest_release("chthollyphile", "folia-major")?;
        let version = release.strip_tag("v")?;
        if let Some(outcome) = update.check_version(version) {
            return Ok(outcome);
        }
        let asset = release
            .asset(&format!("folia-major-{version}-linux-x64.tar.gz"))?;
        let pin = update.pin_asset(version, asset)?;
        Ok(update.write_pin(pin, Some(&release.html_url)))
    });
}

fn kache(registry: &mut Registry) {
    registry.build("tsuki.kache", BuildCost::Trivial);
    registry.update("kache", |update| {
        let release = github::latest_release("kunobi-ninja", "kache")?;
        let version = release.strip_tag("v")?;
        if let Some(outcome) = update.check_version(version) {
            return Ok(outcome);
        }
        let asset =
            release.asset("kache-x86_64-unknown-linux-musl.tar.gz")?;
        let pin = update.pin_asset(version, asset)?;
        Ok(update.write_pin(pin, Some(&release.html_url)))
    });
}

fn metacubexd(registry: &mut Registry) {
    registry.build("tsuki.metacubexd", BuildCost::Trivial);
    registry.update("metacubexd", |update| {
        let release = github::latest_release("MetaCubeX", "metacubexd")?;
        let version = release.strip_tag("v")?;
        if let Some(outcome) = update.check_version(version) {
            return Ok(outcome);
        }
        let asset = release.asset("compressed-dist.tgz")?;
        let pin = update.pin_asset(version, asset)?;
        Ok(update.write_pin(pin, Some(&release.html_url)))
    });
}

fn monaspace(registry: &mut Registry) {
    registry.build("tsuki.monaspace", BuildCost::Trivial);
    registry.update("monaspace", |update| {
        let release = github::latest_release("githubnext", "monaspace")?;
        let version = release.strip_tag("v")?;
        if let Some(outcome) = update.check_version(version) {
            return Ok(outcome);
        }
        let asset = release
            .asset(&format!("monaspace-nerdfonts-v{version}.zip"))?;
        let pin = update.pin_asset(version, asset)?;
        Ok(update.write_pin(pin, Some(&release.html_url)))
    });
}

fn monstar(registry: &mut Registry) {
    registry.build("tsuki.monstar", BuildCost::Trivial);
    registry.update("monstar", |update| {
        let release = github::latest_release("rockorager", "monstar")?;
        let version = release.strip_tag("v")?;
        if let Some(outcome) = update.check_version(version) {
            return Ok(outcome);
        }
        let asset = release
            .asset(&format!("monstar-{version}-x86_64-linux.tar.gz"))?;
        let pin = update.pin_asset(version, asset)?;
        Ok(update.write_pin(pin, Some(&release.html_url)))
    });
}

fn peerbanhelper(registry: &mut Registry) {
    registry.build("tsuki.peerbanhelper", BuildCost::Trivial);
    registry.update("peerbanhelper", |update| {
        let release = github::latest_release("PBH-BTN", "PeerBanHelper")?;
        let version = release.strip_tag("v")?;
        if let Some(outcome) = update.check_version(version) {
            return Ok(outcome);
        }
        let asset =
            release.asset(&format!("PeerBanHelper_{version}.zip"))?;
        let pin = update.pin_asset(version, asset)?;
        Ok(update.write_pin(pin, Some(&release.html_url)))
    });
}

fn rust_analyzer(registry: &mut Registry) {
    registry.build("tsuki.rust.rust-analyzer", BuildCost::Trivial);
    registry.update("rust.rust-analyzer", |update| {
        let release =
            github::latest_release("rust-lang", "rust-analyzer")?;
        let version = release.tag.as_str();
        if let Some(outcome) = update.check_version(version) {
            return Ok(outcome);
        }
        let asset =
            release.asset("rust-analyzer-x86_64-unknown-linux-gnu.gz")?;
        let pin = update.pin_asset(version, asset)?;
        Ok(update.write_pin(pin, Some(&release.html_url)))
    });
}

fn rust_glancer(registry: &mut Registry) {
    registry.build("tsuki.rust-glancer", BuildCost::Trivial);
    registry.update("rust-glancer", |update| {
        let release =
            github::latest_release("rust-glancer", "rust-glancer")?;
        let version = release.strip_tag("v")?;
        if let Some(outcome) = update.check_version(version) {
            return Ok(outcome);
        }
        let asset =
            release.asset("rust-glancer-x86_64-unknown-linux-gnu.tar.gz")?;
        let pin = update.pin_asset(version, asset)?;
        Ok(update.write_pin(pin, Some(&release.html_url)))
    });
}

fn sing_box(registry: &mut Registry) {
    registry.build("tsuki.sing-box", BuildCost::Trivial);
    registry.update("sing-box", |update| {
        let release = github::latest_release("SagerNet", "sing-box")?;
        let version = release.strip_tag("v")?;
        if let Some(outcome) = update.check_version(version) {
            return Ok(outcome);
        }
        let asset = release.asset(&format!(
            "sing-box-{version}-linux-amd64-musl.tar.gz"
        ))?;
        let pin = update.pin_asset(version, asset)?;
        Ok(update.write_pin(pin, Some(&release.html_url)))
    });
}

fn sonora(registry: &mut Registry) {
    registry.build("tsuki.sonora", BuildCost::Trivial);
    registry.update("sonora", |update| {
        let release = github::latest_release("sonorahq", "sonora")?;
        let version = release.strip_tag("v")?;
        if let Some(outcome) = update.check_version(version) {
            return Ok(outcome);
        }
        let asset = release.asset(&format!(
            "sonora-v{version}-x86_64-unknown-linux-gnu"
        ))?;
        let mut pin = update.pin_asset(version, asset)?;
        update.resolve_fixed_output_hash(
            &mut pin,
            "upstreamHash",
            "upstream",
        )?;
        Ok(update.write_pin(pin, Some(&release.html_url)))
    });
}

fn xkcd_script(registry: &mut Registry) {
    registry.build("tsuki.xkcd-script", BuildCost::Trivial);
    registry.update("xkcd-script", |update| {
        let release = github::latest_release("ipython", "xkcd-font")?;
        let version = release.strip_tag("v")?;
        if let Some(outcome) = update.check_version(version) {
            return Ok(outcome);
        }
        let asset =
            release.asset(&format!("xkcd-script-{version}.otf"))?;
        let pin = update.pin_asset(version, asset)?;
        Ok(update.write_pin(pin, Some(&release.html_url)))
    });
}

fn zed(registry: &mut Registry) {
    registry.build("tsuki.zed", BuildCost::Trivial);
    registry.update("zed", |update| {
        let release = github::latest_release("zed-industries", "zed")?;
        let version = release.strip_tag("v")?;
        if let Some(outcome) = update.check_version(version) {
            return Ok(outcome);
        }
        let asset = release.asset("zed-linux-x86_64.tar.gz")?;
        let pin = update.pin_asset(version, asset)?;
        Ok(update.write_pin(pin, Some(&release.html_url)))
    });
}

// --- GitHub tagged source builds ---

fn caddy(registry: &mut Registry) {
    registry.build("tsuki.caddy", BuildCost::Medium);
    registry.update("caddy", |update| {
        let release = github::latest_release("caddyserver", "caddy")?;
        let version = release.strip_tag("v")?;
        if let Some(outcome) = update.check_version(version) {
            return Ok(outcome);
        }
        let mut pin = update.pin_github_tag(version, &release)?;
        update.resolve_fixed_output_hash(
            &mut pin,
            "vendorHash",
            "goModules",
        )?;
        Ok(update.write_pin(pin, Some(&release.html_url)))
    });
}

fn dnscrypt(registry: &mut Registry) {
    registry.build("tsuki.dnscrypt", BuildCost::Trivial);
    registry.update("dnscrypt", |update| {
        let release =
            github::latest_release("DNSCrypt", "dnscrypt-proxy")?;
        let version = release.tag.as_str();
        if let Some(outcome) = update.check_version(version) {
            return Ok(outcome);
        }
        let pin = update.pin_github_tag(version, &release)?;
        Ok(update.write_pin(pin, Some(&release.html_url)))
    });
}

fn hysteria(registry: &mut Registry) {
    registry.build("tsuki.hysteria", BuildCost::Light);
    registry.update("hysteria", |update| {
        let release = github::latest_release("HyNetworks", "hysteria")?;
        let version = release.strip_tag("app/v")?;
        if let Some(outcome) = update.check_version(version) {
            return Ok(outcome);
        }
        let mut pin = update.pin_github_tag(version, &release)?;
        update.resolve_fixed_output_hash(
            &mut pin,
            "vendorHash",
            "goModules",
        )?;
        Ok(update.write_pin(pin, Some(&release.html_url)))
    });
}

fn magpie(registry: &mut Registry) {
    registry.build("tsuki.magpie", BuildCost::Medium);
    registry.update("magpie", |update| {
        let release = github::latest_release("yetone", "magpie")?;
        let version = release.strip_tag("v")?;
        if let Some(outcome) = update.check_version(version) {
            return Ok(outcome);
        }
        let mut pin = update.pin_github_tag(version, &release)?;
        update.resolve_fixed_output_hash(
            &mut pin,
            "vendorHash",
            "goModules",
        )?;
        Ok(update.write_pin(pin, Some(&release.html_url)))
    });
}

fn nushell(registry: &mut Registry) {
    registry.build("tsuki.nushell", BuildCost::Heavy);
    registry.update("nushell", |update| {
        let release = github::latest_release("nushell", "nushell")?;
        let version = release.tag.as_str();
        if let Some(outcome) = update.check_version(version) {
            return Ok(outcome);
        }
        let mut pin = update.pin_github_tag(version, &release)?;
        update.resolve_fixed_output_hash(
            &mut pin,
            "cargoHash",
            "cargoDeps.vendorStaging",
        )?;
        Ok(update.write_pin(pin, Some(&release.html_url)))
    });
}

fn pi_powerline_footer(registry: &mut Registry) {
    registry.build("tsuki.pi-powerline-footer", BuildCost::Trivial);
    registry.update("pi-powerline-footer", |update| {
        let release =
            github::latest_release("nicobailon", "pi-powerline-footer")?;
        let version = release.strip_tag("v")?;
        if let Some(outcome) = update.check_version(version) {
            return Ok(outcome);
        }
        let pin = update.pin_github_tag(version, &release)?;
        Ok(update.write_pin(pin, Some(&release.html_url)))
    });
}

fn pi_subagents_lite(registry: &mut Registry) {
    registry.build("tsuki.pi-subagents-lite", BuildCost::Trivial);
    registry.update("pi-subagents-lite", |update| {
        let release =
            github::latest_release("AlexParamonov", "pi-subagents-lite")?;
        let version = release.strip_tag("v")?;
        if let Some(outcome) = update.check_version(version) {
            return Ok(outcome);
        }
        let pin = update.pin_github_tag(version, &release)?;
        Ok(update.write_pin(pin, Some(&release.html_url)))
    });
}

fn playwright_cli(registry: &mut Registry) {
    registry.build("tsuki.playwright-cli", BuildCost::Trivial);
    registry.update("playwright-cli", |update| {
        let release =
            github::latest_release("microsoft", "playwright-cli")?;
        let version = release.strip_tag("v")?;
        // microsoft/playwright-cli also publishes deprecated stub tags (e.g. v0.180.0)
        // whose empty lockfile breaks prefetch-npm-deps; stay on the 0.1.x series.
        ensure!(
            version.starts_with("0.1."),
            "unexpected playwright-cli tag {}",
            release.tag
        );
        if let Some(outcome) = update.check_version(version) {
            return Ok(outcome);
        }
        let mut pin = update.pin_github_tag(version, &release)?;
        update.resolve_fixed_output_hash(
            &mut pin,
            "npmDepsHash",
            "unwrapped.npmDeps",
        )?;
        Ok(update.write_pin(pin, Some(&release.html_url)))
    });
}

fn shadowsocks(registry: &mut Registry) {
    registry.build("tsuki.shadowsocks", BuildCost::Light);
    registry.update("shadowsocks", |update| {
        let release =
            github::latest_release("shadowsocks", "shadowsocks-rust")?;
        let version = release.strip_tag("v")?;
        if let Some(outcome) = update.check_version(version) {
            return Ok(outcome);
        }
        let mut pin = update.pin_github_tag(version, &release)?;
        update.resolve_fixed_output_hash(
            &mut pin,
            "cargoHash",
            "cargoDeps.vendorStaging",
        )?;
        Ok(update.write_pin(pin, Some(&release.html_url)))
    });
}

fn sillytavern(registry: &mut Registry) {
    registry.build("tsuki.sillytavern", BuildCost::Light);
    registry.update("sillytavern", |update| {
        let release =
            github::latest_release("SillyTavern", "SillyTavern")?;
        let version = release.tag.as_str();
        if let Some(outcome) = update.check_version(version) {
            return Ok(outcome);
        }
        let mut pin = update.pin_github_tag(version, &release)?;
        update.resolve_fixed_output_hash(
            &mut pin,
            "npmDepsHash",
            "npmDeps",
        )?;
        Ok(update.write_pin(pin, Some(&release.html_url)))
    });
}

// --- GitHub HEAD commit builds ---

fn cryslen(registry: &mut Registry) {
    registry.build("tsuki.cryslen", BuildCost::Medium);
    registry.update("cryslen", |update| {
        let (owner, repo) = ("MidAutumnMoon", "cryslen");
        let commit = github::head_commit(owner, repo)?;
        if let Some(outcome) = update.check_commit(&commit) {
            return Ok(outcome);
        }
        let mut pin = update.pin_github_commit(owner, repo, &commit)?;
        update.resolve_fixed_output_hash(
            &mut pin,
            "cargoHash",
            "cargoDeps.vendorStaging",
        )?;
        Ok(update.write_pin(pin, None))
    });
}

fn inori(registry: &mut Registry) {
    registry.build("tsuki.inori", BuildCost::Light);
    registry.update("inori", |update| {
        let (owner, repo) = ("MidAutumnMoon", "InOri");
        let commit = github::head_commit(owner, repo)?;
        if let Some(outcome) = update.check_commit(&commit) {
            return Ok(outcome);
        }
        let mut pin = update.pin_github_commit(owner, repo, &commit)?;
        update.resolve_fixed_output_hash(
            &mut pin,
            "cargoHash",
            "cargoDeps.vendorStaging",
        )?;
        Ok(update.write_pin(pin, None))
    });
}

fn sillytavern_token_estimate(registry: &mut Registry) {
    registry.build("tsuki.sillytavern-token-estimate", BuildCost::Trivial);
    registry.update("sillytavern-token-estimate", |update| {
        let (owner, repo) =
            ("MidAutumnMoon", "sillytavern-token-estimate");
        let commit = github::head_commit(owner, repo)?;
        if let Some(outcome) = update.check_commit(&commit) {
            return Ok(outcome);
        }
        let pin = update.pin_github_commit(owner, repo, &commit)?;
        Ok(update.write_pin(pin, None))
    });
}

// --- CI-only builds ---

/// Targets built in CI without an upstream updater (flake.lock, first-party, or manual).
fn ci_only(registry: &mut Registry) {
    registry.build("tsuki.fish", BuildCost::Heavy);
    registry.build("tsuki.helix", BuildCost::Heavy);
    registry.build("tsuki.lny", BuildCost::Light);
    registry.build("tsuki.localbinbox", BuildCost::Light);
    registry.build("tsuki.mimic-cloud-init", BuildCost::Trivial);
    registry.build("tsuki.niri", BuildCost::Heavy);
    registry.build("tsuki.nix-herder", BuildCost::Light);
    registry.build("tsuki.psd-rs", BuildCost::Medium);
    registry.build("tsuki.system76-scheduler-niri", BuildCost::Medium);
    registry.build("tsuki.zcode", BuildCost::Trivial);

    registry.build("kdePackages.fcitx5-chinese-addons", BuildCost::Medium);
    registry.build("sops-install-secrets", BuildCost::Light);
    registry.build("sudo-rs", BuildCost::Trivial);
    registry.build("xremap-niri", BuildCost::Heavy);
    registry.build("yt-dlp", BuildCost::Light);
    registry.build("zram-generator", BuildCost::Trivial);
}
