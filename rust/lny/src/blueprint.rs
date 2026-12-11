use std::ops::Deref;
use std::path::Component;
use std::path::Path;
use std::path::PathBuf;
use std::str::FromStr;

use itertools::Itertools as _;
use rootcause::Report;
use rootcause::Result;
use rootcause::bail;
use rootcause::prelude::ResultExt as _;
use serde::Deserialize;
use serde::Serialize;
use tap::Tap as _;
use tracing::debug;
use tracing::trace;

const CURRENT_BLUEPRINT_VERSION: usize = 1;

#[derive(Debug, Hash, PartialEq, Eq, Clone, Serialize)]
#[serde(transparent)]
pub struct AbsPath(PathBuf);

impl AbsPath {
    #[cfg(test)]
    pub fn from_test_str(input: &str) -> Result<Self> {
        use serde::de::IntoDeserializer as _;
        use serde::de::value::Error as DeError;
        use serde::de::value::StrDeserializer;

        let deserializer: StrDeserializer<DeError> =
            input.into_deserializer();
        Ok(Self::deserialize(deserializer)?)
    }
}

impl Deref for AbsPath {
    type Target = Path;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl AsRef<Path> for AbsPath {
    fn as_ref(&self) -> &Path {
        self
    }
}

impl<'de> Deserialize<'de> for AbsPath {
    fn deserialize<D>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        use serde::de::Error as DeError;

        fn validate(raw: &str) -> Result<PathBuf> {
            let path = PathBuf::from(raw);
            if !path.is_absolute() {
                bail!(r#"Path must be absolute: "{}""#, path.display());
            }
            if path
                .components()
                .any(|component| matches!(component, Component::ParentDir))
            {
                bail!(
                    r#"Path must not contain ".." components: "{}""#,
                    path.display(),
                );
            }
            Ok(path)
        }

        let raw = String::deserialize(deserializer)?;
        let path = validate(&raw).map_err(DeError::custom)?;
        trace!(?path);
        Ok(Self(path))
    }
}

#[derive(Deserialize, Serialize, Debug)]
#[serde(try_from = "UnvalidatedBlueprint")]
pub struct Blueprint(UnvalidatedBlueprint);

#[derive(Deserialize, Serialize, Debug)]
#[serde(deny_unknown_fields)]
struct UnvalidatedBlueprint {
    version: usize,
    symlinks: Vec<Symlink>,
}

impl Blueprint {
    #[tracing::instrument]
    pub fn from_file(path: &Path) -> Result<Self> {
        debug!("read the blueprint file");
        if !path.is_file() {
            bail!(r#"The given path "{}" is not file"#, path.display());
        }
        let raw = fs_err::read_to_string(path)?;
        Ok(Self::from_str(&raw)
            .context("Failed to parse the blueprint's content")?)
    }

    pub fn len(&self) -> usize {
        self.0.symlinks.len()
    }

    pub fn into_symlinks(self) -> Vec<Symlink> {
        self.0.symlinks
    }
}

impl TryFrom<UnvalidatedBlueprint> for Blueprint {
    type Error = Report;

    #[tracing::instrument(skip_all)]
    fn try_from(raw: UnvalidatedBlueprint) -> Result<Self> {
        debug!("validate the blueprint");
        if raw.version != CURRENT_BLUEPRINT_VERSION {
            bail!(
                r#"Blueprint version mismatch, expect "{}", got "{}""#,
                CURRENT_BLUEPRINT_VERSION,
                raw.version
            );
        }
        if let Some([left, right]) = raw
            .symlinks
            .iter()
            .array_combinations::<2>()
            .find(|[left, right]| left.dst_overlaps(right))
        {
            bail!(
                r#"Conflicting symlink destinations "{}" and "{}" overlap"#,
                left.dst.display(),
                right.dst.display()
            );
        }
        if !raw
            .symlinks
            .iter()
            .all(|symlink| symlink.src != symlink.dst)
        {
            bail!(
                "Some symlinks have identical src and dst, \
                which would produce a self-referential symlink"
            );
        }
        Ok(Self(raw))
    }
}

impl FromStr for Blueprint {
    type Err = Report;

    #[tracing::instrument(skip_all)]
    fn from_str(raw: &str) -> std::result::Result<Self, Self::Err> {
        debug!("try parse the input as json");
        Ok(serde_json::from_str::<Self>(raw)
            .context("Blueprint contains invalid JSON")?
            .tap(|blueprint| trace!(?blueprint)))
    }
}

#[derive(Deserialize, Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Symlink {
    pub src: AbsPath,
    pub dst: AbsPath,
}

impl Symlink {
    pub fn same_dst(&self, other: &Self) -> bool {
        self.dst == other.dst
    }

    pub fn dst_is_ancestor_of(&self, other: &Self) -> bool {
        self.dst != other.dst && other.dst.starts_with(&self.dst)
    }

    pub fn dst_overlaps(&self, other: &Self) -> bool {
        self.same_dst(other)
            || self.dst_is_ancestor_of(other)
            || other.dst_is_ancestor_of(self)
    }

    pub fn same_src(&self, other: &Self) -> bool {
        self.src == other.src
    }
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "Tests")]
#[expect(clippy::expect_used, reason = "Tests")]
mod test {
    use super::*;
    use serde::de::IntoDeserializer as _;

    #[test]
    fn abs_path_validation() {
        AbsPath::from_test_str("/home/foo").unwrap();
        AbsPath::from_test_str("/").unwrap();

        assert!(
            AbsPath::from_test_str("wow")
                .unwrap_err()
                .to_string()
                .contains("Path must be absolute")
        );
        assert!(
            AbsPath::from_test_str("/home/../etc")
                .unwrap_err()
                .to_string()
                .contains("..")
        );
    }

    #[test]
    fn symlinks_are_unique() {
        let json = serde_json::json!({
            "version": CURRENT_BLUEPRINT_VERSION,
            "symlinks": [
                { "src": "/a", "dst": "/tar" },
                { "src": "/b", "dst": "/tar" },
            ]
        });
        let error = Blueprint::deserialize(json.into_deserializer())
            .expect_err("duplicate destinations should be rejected");
        let message = error.to_string();

        assert!(message.contains("Conflicting"));
        assert!(message.contains("/tar"));
    }

    #[test]
    fn reject_unsupported_version() {
        let json = serde_json::json!({
            "version": CURRENT_BLUEPRINT_VERSION + 1,
            "symlinks": [],
        });
        let error = Blueprint::deserialize(json.into_deserializer())
            .expect_err("unsupported versions should be rejected");

        assert!(error.to_string().contains("version mismatch"));
    }

    #[test]
    fn reject_nested_destinations() {
        let json = serde_json::json!({
            "version": CURRENT_BLUEPRINT_VERSION,
            "symlinks": [
                { "src": "/a", "dst": "/target" },
                { "src": "/b", "dst": "/target/child" },
            ]
        });
        let error = Blueprint::deserialize(json.into_deserializer())
            .expect_err("nested destinations should be rejected");
        let message = error.to_string();

        assert!(message.contains("/target"));
        assert!(message.contains("/target/child"));
    }

    #[test]
    fn be_strict_when_parsing() {
        let json = serde_json::json!({
            "version": CURRENT_BLUEPRINT_VERSION,
            "yolo": "once",
            "symlinks": [{ "src": "/", "dst": "/", "aa": "bb" }]
        });
        Blueprint::deserialize(json.into_deserializer()).unwrap_err();
    }

    #[test]
    fn reject_self_referential_symlink() {
        let json = serde_json::json!({
            "version": CURRENT_BLUEPRINT_VERSION,
            "symlinks": [
                { "src": "/foo", "dst": "/foo" }
            ]
        });
        let res = Blueprint::deserialize(json.into_deserializer());
        assert!(res.is_err());
        assert!(
            res.expect_err("it should error")
                .to_string()
                .contains("self-referential")
        );
    }

    #[test]
    fn serialization_round_trips() {
        let json = serde_json::json!({
            "version": CURRENT_BLUEPRINT_VERSION,
            "symlinks": [{ "src": "/a", "dst": "/tar" }]
        });
        let blueprint =
            Blueprint::deserialize(json.into_deserializer()).unwrap();
        let serialized = serde_json::to_string(&blueprint).unwrap();
        assert_eq!(
            serialized,
            r#"{"version":1,"symlinks":[{"src":"/a","dst":"/tar"}]}"#
        );

        let reparsed = Blueprint::from_str(&serialized).unwrap();
        assert_eq!(reparsed.into_symlinks(), blueprint.into_symlinks());
    }
}
