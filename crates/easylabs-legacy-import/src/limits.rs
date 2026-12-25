//! The bounds the importer works within. They come from the caller.

use easylabs_ir::{GraphLimits, Hardware, Limits, SafetyProfile};

/// How much the importer may read, visit and copy.
///
/// The importer has no bound of its own: every read, every folder walk and every copy is
/// held to these values. [`LegacyLimits::from_limits`] takes them from the limits of the
/// project the files are carried into. Whatever the values, a JSON file is never larger
/// than the strict reader of `easylabs-ir` accepts ([`easylabs_ir::MAX_JSON_BYTES`]); the
/// earlier application wrote none larger either.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LegacyLimits {
    /// The largest file, in bytes, that is read as a whole: every JSON file and every text
    /// file of a dataset.
    pub max_file_bytes: u64,
    /// The largest file of weights, in bytes, whose tensors are read to carry them over.
    /// The file is held in memory while it is converted, together with its tensors (of the
    /// same types) and the new file, so a conversion needs about three times this much.
    pub max_weight_bytes: u64,
    /// How many bytes of a file the detector reads at most. A file whose kind is not clear
    /// after that many bytes is reported as cut off, not guessed at.
    pub max_probe_bytes: u64,
    /// The largest header of a safetensors file, in bytes.
    pub max_header_bytes: u64,
    /// How many files and folders a folder survey visits at most.
    pub max_folder_entries: usize,
    /// How many folders deep a folder survey goes at most.
    pub max_folder_depth: usize,
    /// The largest file, in bytes, that is copied unchanged into the new project folder.
    /// A larger file stays where it is; its outcome says so. A copy is streamed, so this
    /// bounds the disk space of one copy, not memory.
    pub max_copy_bytes: u64,
    /// How many bytes a migration writes into the new project folder at most, copies and
    /// made files together. A file that would pass the budget is not written; its outcome
    /// says so. The report of the migration and its journal are not counted, as the report
    /// has to be written whatever else was: it takes at most half of this value and at most
    /// [`LegacyLimits::max_report_bytes`] instead.
    pub max_output_bytes: u64,
    /// How many bytes the report of a migration takes at most, and the entries of the reports
    /// of all its files together while they are held in memory. Entries past it are left out
    /// and counted ([`crate::ImportReport::omitted`]).
    pub max_report_bytes: u64,
    /// How many bytes the entries of the summary of one file take at most, as compact
    /// JSON. Entries past it are left out and counted ([`crate::Summary::omitted`]). The
    /// entries of the reports of one file take at most this much too, and at most four
    /// times the size of the file plus 64 KiB; entries past it are counted
    /// ([`crate::ImportReport::omitted`]).
    pub max_summary_bytes: u64,
    /// The longest name of a new file, in bytes, without its extension and with everything the
    /// import adds to it (`-pretraining`).
    pub max_name_bytes: usize,
    /// The longest identifier, in bytes, that a name of the earlier application may become:
    /// a node id or a parameter name.
    pub max_identifier_bytes: usize,
    /// The longest text, in bytes, that is carried into a parameter of a graph. A longer
    /// text is reported as not carried over.
    pub max_text_bytes: usize,
    /// The largest number of nodes of a graph a migration writes.
    pub max_nodes: usize,
    /// The largest number of outputs of such a graph.
    pub max_outputs: usize,
    /// The largest number of inputs of one of its nodes.
    pub max_inputs_per_node: usize,
    /// The largest number of parameters of one of its nodes.
    pub max_params_per_node: usize,
}

impl LegacyLimits {
    /// The bounds that follow from the `limits` of the project the files are carried into.
    ///
    /// Whole files, probes, weights and copies follow `files.max_file_bytes` (64 MiB in the
    /// standard profile): weights are held in memory while they are converted, and a copy
    /// is meant as an archive of the small files of the old project, not of its large
    /// models and datasets, which stay where they are unless the caller allows more.
    /// Everything a migration writes together follows `files.max_streamed_bytes`. The
    /// summary of a file may take as many bytes as the largest JSON file that is read (the
    /// smaller of `files.max_file_bytes` and [`easylabs_ir::MAX_JSON_BYTES`]): a summary
    /// need not be larger than a file it summarizes may be. The report of all files may take
    /// as many bytes as sixteen of those, but not more than a file that is read as a whole, as
    /// it is held in memory. The entries of a folder follow `files.max_entries`, names and
    /// texts the graph limits. A folder cannot be deeper than it has entries, so the depth
    /// follows the entries.
    ///
    /// The names of new files also keep the bound of the strictest safety profile, whatever
    /// `limits` allows: under a longer name a graph could not be saved and a dataset not be
    /// trained on once the user chooses that profile.
    pub fn from_limits(limits: &Limits) -> Self {
        // The bound for names is the same on every machine.
        let strictest = SafetyProfile::Learning.limits(&Hardware { memory_mib: 0 });
        let names = strictest.graph.max_identifier_bytes;
        let reader = u64::try_from(easylabs_ir::MAX_JSON_BYTES).unwrap_or(u64::MAX);
        let json = limits.files.max_file_bytes.min(reader);
        Self {
            max_file_bytes: limits.files.max_file_bytes,
            max_weight_bytes: limits.files.max_file_bytes,
            max_probe_bytes: limits.files.max_file_bytes,
            max_header_bytes: limits.files.max_file_bytes,
            max_folder_entries: limits.files.max_entries,
            max_folder_depth: limits.files.max_entries,
            max_copy_bytes: limits.files.max_file_bytes,
            max_output_bytes: limits.files.max_streamed_bytes,
            max_report_bytes: json.saturating_mul(16).min(limits.files.max_file_bytes),
            max_summary_bytes: json,
            max_name_bytes: limits.graph.max_identifier_bytes.min(names),
            max_identifier_bytes: limits.graph.max_identifier_bytes,
            max_text_bytes: limits.graph.max_text_bytes,
            max_nodes: limits.graph.max_nodes,
            max_outputs: limits.graph.max_outputs,
            max_inputs_per_node: limits.graph.max_inputs_per_node,
            max_params_per_node: limits.graph.max_params_per_node,
        }
    }

    /// The bounds a graph has to keep before a migration writes it: those the project it is
    /// written into will hold it to.
    pub(crate) fn graph_limits(&self) -> GraphLimits {
        GraphLimits {
            max_nodes: self.max_nodes,
            max_inputs_per_node: self.max_inputs_per_node,
            max_params_per_node: self.max_params_per_node,
            max_outputs: self.max_outputs,
            max_identifier_bytes: self.max_identifier_bytes,
            max_text_bytes: self.max_text_bytes,
        }
    }

    /// The bound for reading a JSON file as a whole: the smaller of
    /// [`LegacyLimits::max_file_bytes`] and what the strict reader accepts.
    pub(crate) fn json_bytes(&self) -> u64 {
        let reader = u64::try_from(easylabs_ir::MAX_JSON_BYTES).unwrap_or(u64::MAX);
        self.max_file_bytes.min(reader)
    }
}
