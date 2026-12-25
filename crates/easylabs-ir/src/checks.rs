//! The value checks the file formats share.

use crate::{
    BlockUse, FileKind, FormatError, GraphLimits, ParamValue, check_file_identifier,
    check_identifier, file_name_key, graph_error::preview, path_rules::path_fault,
};
use std::{collections::BTreeSet, fmt};

/// Whether `value` is a SHA-256 checksum as EasyLabs writes it: 64 lower-case hex digits.
pub(crate) fn is_sha256(value: &str) -> bool {
    let hex = |byte: u8| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte);
    value.len() == 64 && value.bytes().all(hex)
}

/// Checks values of one kind of file and words the refusals for it.
pub(crate) struct Checker {
    file: FileKind,
}

impl Checker {
    /// A checker for values of `file`.
    pub(crate) fn new(file: FileKind) -> Self {
        Self { file }
    }

    /// The refusal of the value in `field`.
    pub(crate) fn invalid(&self, field: &str, reason: impl fmt::Display) -> FormatError {
        FormatError::Invalid {
            file: self.file,
            field: field.to_owned(),
            reason: reason.to_string(),
        }
    }

    /// Refuses `found` if it is larger than `maximum`.
    pub(crate) fn at_most<N: PartialOrd + fmt::Display>(
        &self,
        field: &str,
        found: N,
        maximum: N,
    ) -> Result<(), FormatError> {
        if found > maximum {
            Err(self.invalid(field, format!("{found} is over the limit of {maximum}")))
        } else {
            Ok(())
        }
    }

    /// Checks a text for people: not empty, at most `max_bytes` long, no control character.
    pub(crate) fn text(
        &self,
        field: &str,
        value: &str,
        max_bytes: usize,
    ) -> Result<(), FormatError> {
        if value.is_empty() {
            return Err(self.invalid(field, "it is empty"));
        }
        if value.len() > max_bytes {
            let reason = format!("it is {} bytes long, the limit is {max_bytes}", value.len());
            return Err(self.invalid(field, reason));
        }
        if value.chars().any(char::is_control) {
            return Err(self.invalid(field, "it contains a control character"));
        }
        Ok(())
    }

    /// Checks a name under the rule of [`check_identifier`].
    pub(crate) fn identifier(
        &self,
        field: &str,
        value: &str,
        max_bytes: usize,
    ) -> Result<(), FormatError> {
        check_identifier(value, max_bytes)
            .map_err(|fault| self.invalid(field, format!("it is not an identifier: {fault}")))
    }

    /// Checks a name that becomes part of a file or folder name, under the rule of
    /// [`check_file_identifier`].
    pub(crate) fn file_identifier(
        &self,
        field: &str,
        value: &str,
        max_bytes: usize,
    ) -> Result<(), FormatError> {
        check_file_identifier(value, max_bytes).map_err(|fault| {
            self.invalid(
                field,
                format!("it cannot be the name of a file or folder: {fault}"),
            )
        })
    }

    /// Checks a SHA-256 checksum: 64 lower-case hex digits.
    pub(crate) fn sha256(&self, field: &str, value: &str) -> Result<(), FormatError> {
        if is_sha256(value) {
            Ok(())
        } else {
            Err(self.invalid(
                field,
                "it is not a SHA-256 checksum of 64 lower-case hex digits",
            ))
        }
    }

    /// Checks the path of a file inside the project folder, as text.
    ///
    /// The path is written with `/`, is not absolute, names no drive, share or stream, and
    /// has no empty, `.` or `..` part. No part ends in a dot or a space, holds a character
    /// Windows does not allow, or is the name of a Windows device, so that the same path
    /// means the same file everywhere.
    ///
    /// This is a check of the text only. Whether the path passes through a symbolic link
    /// or a junction on disk is known only to
    /// [`resolve_in_project`](crate::resolve_in_project), which every reader and writer of
    /// such a path has to use.
    pub(crate) fn relative_path(
        &self,
        field: &str,
        value: &str,
        max_bytes: usize,
    ) -> Result<(), FormatError> {
        self.text(field, value, max_bytes)?;
        match path_fault(value) {
            Some(reason) => Err(self.invalid(field, reason)),
            None => Ok(()),
        }
    }

    /// Checks the use of a block: its id and its parameters, against the bounds a graph
    /// node has.
    pub(crate) fn block_use(
        &self,
        field: &str,
        block: &BlockUse,
        limits: &GraphLimits,
    ) -> Result<(), FormatError> {
        self.identifier(
            &format!("{field}.id"),
            block.id.as_str(),
            limits.max_identifier_bytes,
        )?;
        let params = format!("{field}.params");
        self.at_most(&params, block.params.len(), limits.max_params_per_node)?;
        for (name, value) in &block.params {
            check_identifier(name, limits.max_identifier_bytes).map_err(|fault| {
                self.invalid(
                    &params,
                    format!(
                        "the name \"{}\" is not an identifier: {fault}",
                        preview(name)
                    ),
                )
            })?;
            let param = format!("{params}.{name}");
            match value {
                ParamValue::Float(number) if !number.is_finite() => {
                    return Err(self.invalid(&param, "it is not a finite number"));
                }
                ParamValue::Text(text) => {
                    self.at_most(&param, text.len(), limits.max_text_bytes)?
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Checks every item of a list with `check`, which is given the field of the item, and
    /// refuses a list that is longer than `max_entries` or holds the same key twice. `key`
    /// is the name of the field that holds the key of an item, and how to read it.
    ///
    /// Keys that differ in case only count as the same key: they are names of files or
    /// folders, or become part of them, and Windows does not tell them apart.
    pub(crate) fn list<T>(
        &self,
        field: &str,
        items: &[T],
        max_entries: usize,
        key: (&str, fn(&T) -> &str),
        check: impl Fn(&str, &T) -> Result<(), FormatError>,
    ) -> Result<(), FormatError> {
        let (key_field, read_key) = key;
        self.at_most(field, items.len(), max_entries)?;
        let mut seen = BTreeSet::new();
        for (index, item) in items.iter().enumerate() {
            let place = format!("{field}[{index}]");
            check(&place, item)?;
            let key = read_key(item);
            if !seen.insert(file_name_key(key)) {
                let reason = format!(
                    "\"{}\" is used more than once (names that differ in case only count as one)",
                    preview(key)
                );
                return Err(self.invalid(&format!("{place}.{key_field}"), reason));
            }
        }
        Ok(())
    }

    /// Refuses an empty list.
    pub(crate) fn not_empty<T>(&self, field: &str, items: &[T]) -> Result<(), FormatError> {
        if items.is_empty() {
            Err(self.invalid(field, "it is empty"))
        } else {
            Ok(())
        }
    }
}
