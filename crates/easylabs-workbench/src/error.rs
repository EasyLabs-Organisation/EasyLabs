//! The errors of this crate, each with a stable code.

/// What went wrong in the workbench. Each kind has a stable code `EL-WB-<NNN>`.
///
/// Codes `001` to `099` belong to the workbench itself (tasks, home folder, settings, layouts,
/// key bindings); codes `101` and above are answers of a [`Core`](crate::Core) that the
/// gateway gives itself, for example `FakeCore` or a method the real core does not offer yet.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum WbError {
    /// The work of a background task panicked.
    #[error("a background task stopped unexpectedly: {message}")]
    TaskPanicked {
        /// The message of the panic, or a note that it had none.
        message: String,
    },
    /// The background runner cannot be set up as asked.
    #[error("the background runner cannot start: {reason}")]
    TaskRunner {
        /// Why not.
        reason: String,
    },
    /// The EasyLabs folder of the user is not known.
    #[error("the EasyLabs folder cannot be found: {reason}")]
    HomeUnknown {
        /// Why not.
        reason: String,
    },
    /// The settings file exists but cannot be read.
    #[error("the settings file cannot be read: {detail}")]
    SettingsUnreadable {
        /// What the system or the reader said.
        detail: String,
    },
    /// The settings file is not one valid JSON document.
    #[error("the settings file is not valid JSON: {detail}")]
    SettingsSyntax {
        /// What the reader said.
        detail: String,
    },
    /// The settings file holds a field this version does not know, or a value of the
    /// wrong kind.
    #[error("the settings file does not have the expected form: {detail}")]
    SettingsFormat {
        /// What does not fit, with the name of the field where it is known.
        detail: String,
    },
    /// A setting has a value outside what it allows.
    #[error("the setting \"{field}\" {reason}")]
    SettingValue {
        /// The place of the setting in the file, for example `appearance.scale_percent`.
        field: String,
        /// What is wrong, as the rest of the sentence.
        reason: String,
    },
    /// The settings file was written by a newer version of EasyLabs.
    #[error(
        "the settings file was written by a newer version of EasyLabs (format {found}); this \
         version reads format {supported}. The file is kept and set aside when you save"
    )]
    SettingsNewer {
        /// The version the file states.
        found: u32,
        /// The version this program reads and writes.
        supported: u32,
    },
    /// The settings file does not state its version.
    #[error("the settings file does not state its format version: {detail}")]
    SettingsVersion {
        /// What is missing or wrong.
        detail: String,
    },
    /// The settings could not be written.
    #[error("the settings could not be saved: {detail}")]
    SettingsWrite {
        /// What the writer said.
        detail: String,
    },
    /// The folder of the settings belongs to another account, since EasyLabs was started with `sudo`
    /// once, and nothing can be saved there.
    #[error("the folder of the settings belongs to another account; this gives it back: {command}")]
    SettingsOfAnotherAccount {
        /// The command that gives it back to the person, for a terminal.
        command: String,
    },
    /// Something other than a file stands where the settings file belongs.
    #[error("\"{path}\" is not a file, so the settings cannot be saved there")]
    SettingsNotAFile {
        /// The path of the settings file.
        path: String,
    },
    /// A settings file that cannot be read could not be set aside before saving.
    #[error("the old settings file could not be set aside: {detail}")]
    SettingsSetAside {
        /// What the system said.
        detail: String,
    },
    /// An older settings file could not be brought to the current format.
    #[error("the settings of format {from} could not be updated: {detail}")]
    SettingsMigration {
        /// The version the file was written in.
        from: u32,
        /// What went wrong.
        detail: String,
    },
    /// The settings of the earlier application could not be read.
    #[error("the settings of the earlier application could not be read: {detail}")]
    LegacyUnreadable {
        /// What the system said.
        detail: String,
    },
    /// Something other than a plain file stands where the earlier settings belong.
    #[error("the settings of the earlier application are not a plain file")]
    LegacyNotAFile,
    /// The settings of the earlier application are larger than that application allowed.
    #[error("the settings of the earlier application are larger than {limit} bytes")]
    LegacyTooLarge {
        /// The largest size the earlier application wrote.
        limit: u64,
    },
    /// The settings of the earlier application are not valid JSON.
    #[error("the settings of the earlier application are damaged: {detail}")]
    LegacyMalformed {
        /// What the reader said.
        detail: String,
    },
    /// The settings of the earlier application are of an unknown kind or hold unknown fields.
    #[error("the settings of the earlier application are of a kind this version does not know")]
    LegacyUnknownSchema,
    /// A value in the settings of the earlier application is not valid.
    #[error("the setting \"{field}\" of the earlier application is not valid")]
    LegacyValue {
        /// The name of the field in the old file.
        field: &'static str,
    },
    /// A pane appears twice in one arrangement.
    #[error("the pane \"{pane}\" appears more than once in the arrangement")]
    LayoutDuplicatePane {
        /// The name of the pane.
        pane: &'static str,
    },
    /// A part of a split has no positive size.
    #[error("a part of the arrangement has the size {share}; sizes must be positive numbers")]
    LayoutShare {
        /// The size given.
        share: f32,
    },
    /// A split or a group of tabs holds nothing.
    #[error("a split or a group of tabs in the arrangement is empty")]
    LayoutEmpty,
    /// A group of tabs names a tab it does not have.
    #[error("a group of {tabs} tabs shows tab number {active}, which does not exist")]
    LayoutActiveTab {
        /// The tab shown, counted from 0.
        active: usize,
        /// How many tabs there are.
        tabs: usize,
    },
    /// An arrangement of one area holds a pane of another.
    #[error("the pane \"{pane}\" does not belong to the area \"{area}\"")]
    LayoutForeignPane {
        /// The name of the pane.
        pane: &'static str,
        /// The name of the area.
        area: &'static str,
    },
    /// The name of a saved arrangement cannot be used.
    #[error("the name \"{name}\" cannot be used for an arrangement: {reason}")]
    LayoutName {
        /// The name given.
        name: String,
        /// Why not.
        reason: String,
    },
    /// There is no saved arrangement of this name.
    #[error("there is no saved arrangement called \"{name}\"")]
    LayoutUnknown {
        /// The name given.
        name: String,
    },
    /// A key combination is not written in the expected form.
    #[error("\"{text}\" is not a key combination: {reason}")]
    ShortcutText {
        /// The text given.
        text: String,
        /// What is wrong.
        reason: String,
    },
    /// A key combination is already used by another action where both apply.
    #[error("{chord} is already used by \"{action}\"")]
    ShortcutTaken {
        /// The key combination, as written in the settings.
        chord: String,
        /// The action that has it.
        action: String,
    },
    /// A key binding names an action that does not exist.
    #[error("there is no action called \"{action}\"")]
    ShortcutUnknownAction {
        /// The name given.
        action: String,
    },
    /// Too many background tasks wait for a thread; this one was not started.
    #[error("too many background tasks are waiting; this one was not started")]
    TooManyTasks,
    /// A command line was asked for with an argument the command does not have.
    #[error("the command \"{command}\" has no argument \"{argument}\"")]
    CliUnknownArgument {
        /// The command.
        command: String,
        /// The argument given.
        argument: String,
    },
    /// A command line was asked for without an argument the command needs.
    #[error("the command \"{command}\" needs the argument \"{argument}\"")]
    CliMissingArgument {
        /// The command.
        command: String,
        /// The argument that is missing.
        argument: String,
    },
    /// The value of an argument cannot be written on a command line.
    #[error("the argument \"{argument}\" {reason}")]
    CliArgumentValue {
        /// The argument.
        argument: String,
        /// What is wrong, as the rest of the sentence.
        reason: String,
    },
    /// A command or argument name cannot be written on a command line without quotes.
    #[error(
        "\"{name}\" cannot be a name on the command line; names of commands and arguments \
         are plain words"
    )]
    CliName {
        /// The name given.
        name: String,
    },
    /// The list of actions holds an action twice.
    #[error("the action \"{action}\" is listed twice")]
    ActionDuplicate {
        /// The name of the action.
        action: String,
    },
    /// A key combination is kept free for moving the focus or working the control in focus,
    /// and cannot be given to an action.
    #[error(
        "{chord} moves the focus or works the control in focus and cannot be given to an action"
    )]
    ShortcutReserved {
        /// The key combination.
        chord: String,
    },
    /// The thing asked for does not exist.
    #[error("there is no {what} called \"{name}\"")]
    NotFound {
        /// What kind of thing: `project`, `template`, `graph`, `run`, `block`, `job`, …
        what: &'static str,
        /// Its name.
        name: String,
    },
    /// The thing to be made already exists.
    #[error("a {what} called \"{name}\" already exists")]
    AlreadyExists {
        /// What kind of thing.
        what: &'static str,
        /// Its name.
        name: String,
    },
    /// A run in the free profile was started without the confirmation of the user.
    #[error("the project uses the free profile, which needs your confirmation for every run")]
    FreeProfileNotConfirmed,
    /// A block that is not a variant cannot be discarded.
    #[error("the block \"{block}\" is not a variant, so it cannot be discarded")]
    NotAVariant {
        /// The block.
        block: String,
    },
    /// A run cannot be resumed.
    #[error("the run \"{run}\" cannot be resumed: {reason}")]
    RunNotResumable {
        /// The run.
        run: String,
        /// Why not.
        reason: String,
    },
    /// The work was cancelled on request.
    #[error("cancelled")]
    Cancelled,
    /// The core does not offer this yet.
    #[error("this is not available yet: {method}")]
    NotAvailable {
        /// The method of [`Core`](crate::Core) that has no counterpart.
        method: &'static str,
    },
}

impl WbError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::TaskPanicked { .. } => "EL-WB-001",
            Self::TaskRunner { .. } => "EL-WB-002",
            Self::HomeUnknown { .. } => "EL-WB-003",
            Self::SettingsUnreadable { .. } => "EL-WB-004",
            Self::SettingsSyntax { .. } => "EL-WB-005",
            Self::SettingsFormat { .. } => "EL-WB-006",
            Self::SettingValue { .. } => "EL-WB-007",
            Self::SettingsNewer { .. } => "EL-WB-008",
            Self::SettingsVersion { .. } => "EL-WB-009",
            Self::SettingsWrite { .. } => "EL-WB-010",
            Self::SettingsNotAFile { .. } => "EL-WB-011",
            Self::SettingsSetAside { .. } => "EL-WB-012",
            Self::SettingsMigration { .. } => "EL-WB-013",
            Self::LegacyUnreadable { .. } => "EL-WB-014",
            Self::LegacyNotAFile => "EL-WB-015",
            Self::LegacyTooLarge { .. } => "EL-WB-016",
            Self::LegacyMalformed { .. } => "EL-WB-017",
            Self::LegacyUnknownSchema => "EL-WB-018",
            Self::LegacyValue { .. } => "EL-WB-019",
            Self::LayoutDuplicatePane { .. } => "EL-WB-020",
            Self::LayoutShare { .. } => "EL-WB-021",
            Self::LayoutEmpty => "EL-WB-022",
            Self::LayoutActiveTab { .. } => "EL-WB-023",
            Self::LayoutForeignPane { .. } => "EL-WB-024",
            Self::LayoutName { .. } => "EL-WB-025",
            Self::LayoutUnknown { .. } => "EL-WB-026",
            Self::ShortcutText { .. } => "EL-WB-027",
            Self::ShortcutTaken { .. } => "EL-WB-028",
            Self::ShortcutUnknownAction { .. } => "EL-WB-029",
            Self::TooManyTasks => "EL-WB-030",
            Self::SettingsOfAnotherAccount { .. } => "EL-WB-031",
            Self::CliUnknownArgument { .. } => "EL-WB-050",
            Self::CliMissingArgument { .. } => "EL-WB-051",
            Self::CliArgumentValue { .. } => "EL-WB-052",
            Self::CliName { .. } => "EL-WB-053",
            Self::ActionDuplicate { .. } => "EL-WB-054",
            Self::ShortcutReserved { .. } => "EL-WB-055",
            Self::NotFound { .. } => "EL-WB-101",
            Self::AlreadyExists { .. } => "EL-WB-102",
            Self::FreeProfileNotConfirmed => "EL-WB-103",
            Self::NotAVariant { .. } => "EL-WB-104",
            Self::RunNotResumable { .. } => "EL-WB-105",
            Self::Cancelled => "EL-WB-106",
            Self::NotAvailable { .. } => "EL-WB-107",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::WbError;
    use std::collections::BTreeSet;

    /// One error of every kind. The `match` fails to build when a kind is added and not
    /// listed here.
    fn every_kind() -> Vec<WbError> {
        let text = || "x".to_owned();
        let all = vec![
            WbError::TaskPanicked { message: text() },
            WbError::TaskRunner { reason: text() },
            WbError::HomeUnknown { reason: text() },
            WbError::SettingsUnreadable { detail: text() },
            WbError::SettingsSyntax { detail: text() },
            WbError::SettingsFormat { detail: text() },
            WbError::SettingValue {
                field: text(),
                reason: text(),
            },
            WbError::SettingsNewer {
                found: 2,
                supported: 1,
            },
            WbError::SettingsVersion { detail: text() },
            WbError::SettingsWrite { detail: text() },
            WbError::SettingsOfAnotherAccount { command: text() },
            WbError::SettingsNotAFile { path: text() },
            WbError::SettingsSetAside { detail: text() },
            WbError::SettingsMigration {
                from: 1,
                detail: text(),
            },
            WbError::LegacyUnreadable { detail: text() },
            WbError::LegacyNotAFile,
            WbError::LegacyTooLarge { limit: 1 },
            WbError::LegacyMalformed { detail: text() },
            WbError::LegacyUnknownSchema,
            WbError::LegacyValue { field: "theme" },
            WbError::LayoutDuplicatePane { pane: "graph" },
            WbError::LayoutShare { share: 0.0 },
            WbError::LayoutEmpty,
            WbError::LayoutActiveTab { active: 1, tabs: 1 },
            WbError::LayoutForeignPane {
                pane: "graph",
                area: "train",
            },
            WbError::LayoutName {
                name: text(),
                reason: text(),
            },
            WbError::LayoutUnknown { name: text() },
            WbError::ShortcutText {
                text: text(),
                reason: text(),
            },
            WbError::ShortcutTaken {
                chord: text(),
                action: text(),
            },
            WbError::ShortcutUnknownAction { action: text() },
            WbError::TooManyTasks,
            WbError::CliUnknownArgument {
                command: text(),
                argument: text(),
            },
            WbError::CliMissingArgument {
                command: text(),
                argument: text(),
            },
            WbError::CliArgumentValue {
                argument: text(),
                reason: text(),
            },
            WbError::CliName { name: text() },
            WbError::ActionDuplicate { action: text() },
            WbError::ShortcutReserved { chord: text() },
            WbError::NotFound {
                what: "run",
                name: text(),
            },
            WbError::AlreadyExists {
                what: "project",
                name: text(),
            },
            WbError::FreeProfileNotConfirmed,
            WbError::NotAVariant { block: text() },
            WbError::RunNotResumable {
                run: text(),
                reason: text(),
            },
            WbError::Cancelled,
            WbError::NotAvailable { method: "try_out" },
        ];
        for error in &all {
            match error {
                WbError::TaskPanicked { .. }
                | WbError::TaskRunner { .. }
                | WbError::HomeUnknown { .. }
                | WbError::SettingsUnreadable { .. }
                | WbError::SettingsSyntax { .. }
                | WbError::SettingsFormat { .. }
                | WbError::SettingValue { .. }
                | WbError::SettingsNewer { .. }
                | WbError::SettingsVersion { .. }
                | WbError::SettingsWrite { .. }
                | WbError::SettingsOfAnotherAccount { .. }
                | WbError::SettingsNotAFile { .. }
                | WbError::SettingsSetAside { .. }
                | WbError::SettingsMigration { .. }
                | WbError::LegacyUnreadable { .. }
                | WbError::LegacyNotAFile
                | WbError::LegacyTooLarge { .. }
                | WbError::LegacyMalformed { .. }
                | WbError::LegacyUnknownSchema
                | WbError::LegacyValue { .. }
                | WbError::LayoutDuplicatePane { .. }
                | WbError::LayoutShare { .. }
                | WbError::LayoutEmpty
                | WbError::LayoutActiveTab { .. }
                | WbError::LayoutForeignPane { .. }
                | WbError::LayoutName { .. }
                | WbError::LayoutUnknown { .. }
                | WbError::ShortcutText { .. }
                | WbError::ShortcutTaken { .. }
                | WbError::ShortcutUnknownAction { .. }
                | WbError::TooManyTasks
                | WbError::CliUnknownArgument { .. }
                | WbError::CliMissingArgument { .. }
                | WbError::CliArgumentValue { .. }
                | WbError::CliName { .. }
                | WbError::ActionDuplicate { .. }
                | WbError::ShortcutReserved { .. }
                | WbError::NotFound { .. }
                | WbError::AlreadyExists { .. }
                | WbError::FreeProfileNotConfirmed
                | WbError::NotAVariant { .. }
                | WbError::RunNotResumable { .. }
                | WbError::Cancelled
                | WbError::NotAvailable { .. } => {}
            }
        }
        all
    }

    #[test]
    fn every_kind_has_its_own_code_in_the_right_form() {
        let all = every_kind();
        let codes: BTreeSet<&str> = all.iter().map(WbError::code).collect();
        assert_eq!(codes.len(), all.len(), "two kinds share a code");
        for error in &all {
            let code = error.code();
            let number = code.strip_prefix("EL-WB-").expect(code);
            assert_eq!(number.len(), 3, "{code}");
            assert!(number.bytes().all(|digit| digit.is_ascii_digit()), "{code}");
            assert!(!error.to_string().is_empty(), "{code}");
        }
    }
}
