use super::{ChangeType, NodeDiff, Resolver, Token, YamlMapping, YamlValue};
use std::fmt::{self, Write};
use std::fs;
use std::io;
use std::path::Path;

#[derive(Clone, Debug, PartialEq)]
pub struct YamlDocument {
    pub root: YamlValue,
    pub leading_comments: String,
    pub trailing_comments: String,
    pub(super) comment_only: bool,
}

impl YamlDocument {
    pub fn new(root: YamlValue) -> Self {
        Self {
            root,
            leading_comments: String::new(),
            trailing_comments: String::new(),
            comment_only: false,
        }
    }

    pub fn compose(source: &str) -> io::Result<Option<Self>> {
        super::yaml_document::compose(source)
    }

    pub fn to_yaml(&self) -> String {
        let mut out = self.leading_comments.clone();
        if self.comment_only {
            return out;
        }
        if let YamlValue::Mapping(mapping) = &self.root {
            out.push_str(&mapping.to_yaml());
        } else {
            let mut root = String::new();
            self.root
                .write_after_prefix(0, false, &mut root)
                .expect("writing to String");
            out.push_str(root.strip_prefix([' ', '\n']).unwrap_or(&root));
        }
        out.push_str(&self.trailing_comments);
        out
    }
}

/// The typed object boundary of the provider. The default composer and writer
/// operate on the same ordered nodes as Token and NodeDiff.
pub trait ConfigurationCodec<C> {
    fn compose(&self, source: &str) -> io::Result<Option<YamlDocument>> {
        YamlDocument::compose(source)
    }

    fn represent(&self, value: &C) -> io::Result<YamlValue>;

    fn decode(&self, source: &str, defaults: &C) -> io::Result<C>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatchEvent {
    UnknownKey,
    Override,
}

pub struct ConfigurationProvider;

impl ConfigurationProvider {
    pub fn compose_from_file<C>(
        path: &Path,
        codec: &impl ConfigurationCodec<C>,
    ) -> io::Result<Option<YamlDocument>> {
        codec.compose(&fs::read_to_string(path)?)
    }

    pub fn represent<C>(value: &C, codec: &impl ConfigurationCodec<C>) -> io::Result<YamlValue> {
        codec.represent(value)
    }

    pub fn build_solid_configuration<C>(
        path: &Path,
        default_supplier: impl FnOnce() -> C,
        tokens: &[Token],
        wrap_limit: usize,
        resolver: Option<&mut dyn Resolver<C>>,
        header: &[&str],
        codec: &impl ConfigurationCodec<C>,
    ) -> io::Result<Option<C>> {
        let default = default_supplier();
        let mut file = if path.try_exists()? {
            Self::compose_from_file(path, codec)?
        } else {
            None
        };
        let mut object = Self::represent(&default, codec)?;
        if let Some(ref mut file) = file {
            let resolver = resolver.ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "A resolver is required for an existing configuration",
                )
            })?;
            let mut diff =
                NodeDiff::compute(&mut file.root, &object, tokens, wrap_limit).map_err(invalid)?;
            if file.comment_only && diff.has_next() {
                return Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    "Cannot add keys to a comment-only configuration",
                ));
            }
            diff.apply_with(|kind, name| match kind {
                ChangeType::Add => resolver.on_diff_add(name),
                ChangeType::Remove => resolver.on_diff_remove(name),
            })
            .map_err(invalid)?;
            Self::write(path, file, true, header)?;
            let loaded = codec.decode(&fs::read_to_string(path)?, &default)?;
            return Ok(resolver.resolve(loaded));
        }

        Token::inject_node_comments(tokens, &mut object, wrap_limit).map_err(invalid)?;
        Self::write(path, &YamlDocument::new(object), false, header)?;
        Ok(match resolver {
            Some(resolver) => resolver.resolve(default),
            None => Some(default),
        })
    }

    pub fn build_patchable_configuration<C>(
        patch_path: &Path,
        base_path: &Path,
        mut default_supplier: impl FnMut() -> C,
        resolver: &mut impl Resolver<C>,
        header: &[&str],
        codec: &impl ConfigurationCodec<C>,
        mut report: impl FnMut(PatchEvent, &str),
    ) -> io::Result<Option<C>> {
        if !base_path.try_exists()? {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "Patch default needs to be present already. Use \"buildSolidConfiguration\" to create, then create a patch with this",
            ));
        }
        let base_text = fs::read_to_string(base_path).map_err(|error| {
            if error.kind() == io::ErrorKind::NotFound {
                io::Error::new(
                    error.kind(),
                    "Base config disappeared between existence check and load",
                )
            } else {
                error
            }
        })?;
        let base = codec.decode(&base_text, &default_supplier())?;

        if !patch_path.try_exists()? {
            ensure_parent(patch_path)?;
            let mut header_text = String::new();
            for line in header {
                writeln!(header_text, "# {line}").expect("writing to String");
            }
            header_text.push('\n');
            fs::write(patch_path, header_text)?;
            return Ok(resolver.resolve(base));
        }

        let Some(patch) = Self::compose_from_file(patch_path, codec)? else {
            return Ok(resolver.resolve(base));
        };
        let YamlValue::Mapping(patch) = patch.root else {
            return Err(invalid(format!(
                "Patch was not MappingNode, found {}",
                super::node_diff::node_class(&patch.root)
            )));
        };
        let YamlValue::Mapping(mut base) = Self::represent(&base, codec)? else {
            return Err(invalid("Base node was not MappingNode"));
        };
        Self::merge_nodes(&mut base, &patch, &mut report);
        let loaded = codec.decode(&base.to_yaml(), &default_supplier())?;
        Ok(resolver.resolve(loaded))
    }

    pub fn merge_nodes(
        base: &mut YamlMapping,
        patch: &YamlMapping,
        mut report: impl FnMut(PatchEvent, &str),
    ) {
        base.merge_with(patch, "", &mut report);
    }

    pub fn write(
        path: &Path,
        representation: &YamlDocument,
        already_existed: bool,
        header: &[&str],
    ) -> io::Result<()> {
        ensure_parent(path)?;
        let mut out = String::new();
        if !already_existed && !header.is_empty() {
            for line in header {
                writeln!(out, "#{}", Token::to_comment_line(line)).expect("writing to String");
            }
            out.push('\n');
        }
        out.push_str(&representation.to_yaml());
        fs::write(path, out)
    }

    pub fn serialize(representation: &YamlDocument, mut writer: impl io::Write) -> io::Result<()> {
        writer.write_all(representation.to_yaml().as_bytes())
    }
}

pub(super) fn ensure_parent(path: &Path) -> io::Result<()> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent)?;
    }
    Ok(())
}

fn invalid(error: impl fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error.to_string())
}
