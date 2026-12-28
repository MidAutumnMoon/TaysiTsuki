use std::collections::BTreeMap;

use crate::pin::Pin;
use crate::pin::Source;
use crate::registry::Registry;
use crate::registry::TSUKI_ATTR_PREFIX;

const MISSING: &str = "-";

pub fn render(
    registry: &Registry,
    pins: &BTreeMap<String, Pin>,
) -> String {
    let mut package_rows = Vec::with_capacity(registry.updates.len());
    for &package_name in registry.updates.keys() {
        let attr_path = format!("{TSUKI_ATTR_PREFIX}{package_name}");
        let build = registry.builds.get_key_value(attr_path.as_str());
        let pin = pins.get(package_name);
        package_rows.push([
            package_name,
            pin.map_or(MISSING, |pin| pin.version.as_str()),
            build.map_or(MISSING, |(target, _)| *target),
            source_kind(pin),
            build.map_or(MISSING, |(_, &cost)| cost.label()),
        ]);
    }

    let ci_only_rows: Vec<[&str; 2]> = registry
        .builds
        .iter()
        .filter(|&(target, _)| {
            !target
                .strip_prefix(TSUKI_ATTR_PREFIX)
                .is_some_and(|name| registry.updates.contains_key(name))
        })
        .map(|(&target, &cost)| [target, cost.label()])
        .collect();

    format!(
        "Updatable packages ({})\n{}\n\nCI-only builds ({})\n{}",
        package_rows.len(),
        format_table(
            ["NAME", "VERSION", "TARGET", "KIND", "COST"],
            &package_rows
        ),
        ci_only_rows.len(),
        format_table(["TARGET", "COST"], &ci_only_rows)
    )
}

fn source_kind(pin: Option<&Pin>) -> &'static str {
    let Some(pin) = pin else {
        return "custom";
    };
    match &pin.source {
        Source::Url { .. } => "url",
        Source::Github { tag: Some(_), .. } => "github-tag",
        Source::Github { rev: Some(_), .. } => "github-commit",
        Source::Github { .. } => "github",
    }
}

fn format_table<const COLUMN_COUNT: usize>(
    headers: [&str; COLUMN_COUNT],
    rows: &[[&str; COLUMN_COUNT]],
) -> String {
    let mut widths = headers.map(str::len);
    for row in rows {
        for (width, cell) in widths.iter_mut().zip(row) {
            *width = (*width).max(cell.len());
        }
    }
    let render_row = |cells: &[&str]| {
        cells
            .iter()
            .zip(&widths)
            .map(|(cell, width)| format!("{cell:<width$}", width = *width))
            .collect::<Vec<_>>()
            .join("  ")
            .trim_end()
            .to_owned()
    };
    let mut lines = Vec::with_capacity(rows.len() + 1);
    lines.push(render_row(&headers));
    lines.extend(rows.iter().map(|row| render_row(row)));
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use indoc::indoc;

    use super::render;
    use crate::pin::Pin;
    use crate::pin::SriHash;
    use crate::registry::BuildCost;
    use crate::registry::Outcome;
    use crate::registry::Registry;
    use crate::registry::Update;
    use crate::registry::UpdateHandler;

    fn unused_update(_: &Update<'_>) -> anyhow::Result<Outcome> {
        anyhow::bail!("unused update handler")
    }

    #[test]
    fn renders_packages_and_ci_only_builds() {
        let mut registry = Registry::default();
        registry.build("tsuki.alpha", BuildCost::Light);
        registry.build("tsuki.ci", BuildCost::Heavy);
        registry.build("vendor.other", BuildCost::Trivial);
        let handler: UpdateHandler = unused_update;
        for name in ["alpha", "beta", "gamma", "delta"] {
            registry.update(name, handler);
        }

        let pins = BTreeMap::from([
            (
                "alpha".to_owned(),
                Pin::url("1", "https://example.invalid", SriHash::ZERO),
            ),
            (
                "gamma".to_owned(),
                Pin::github_commit("3", "o", "r", "c", SriHash::ZERO),
            ),
            (
                "delta".to_owned(),
                Pin::github_tag("4", "o", "r", "t", SriHash::ZERO),
            ),
        ]);

        let output = render(&registry, &pins);
        assert_eq!(
            output,
            indoc! {"
                Updatable packages (4)
                NAME   VERSION  TARGET       KIND           COST
                alpha  1        tsuki.alpha  url            Light
                beta   -        -            custom         -
                delta  4        -            github-tag     -
                gamma  3        -            github-commit  -

                CI-only builds (2)
                TARGET        COST
                tsuki.ci      Heavy
                vendor.other  Trivial"
            }
        );
    }
}
