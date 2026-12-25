//! Why weights could not be loaded into a session, or a trainable tensor not frozen.

use easylabs_api::EngineError;

/// Why weights from outside EasyLabs could not be put into the trainable tensors of a
/// session, or a trainable tensor could not be frozen. The session is left as it was.
///
/// The interface reports each as [`EngineError::Parameters`]; the message ends with the
/// code of this error in parentheses.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum ParameterError {
    /// The session has taken a step already; what it is asked to do belongs before the
    /// first one.
    #[error(
        "{action} is done before the first step, and this session has taken {steps_done}; a \
         new session is needed"
    )]
    Started {
        /// What was asked for.
        action: &'static str,
        /// The number of steps the session has taken.
        steps_done: u64,
    },
    /// A name that no trainable tensor of the model has.
    #[error("the model has no trainable tensor \"{name}\"")]
    UnknownParameter {
        /// The name that was given.
        name: String,
    },
    /// Two bindings, or a binding and the list of tensors that keep their starting values,
    /// name the same trainable tensor.
    #[error("the trainable tensor \"{parameter}\" is named twice in the plan")]
    NamedTwice {
        /// The trainable tensor.
        parameter: String,
    },
    /// A trainable tensor gets no weights and is not listed to keep its starting values.
    #[error(
        "the trainable tensor \"{parameter}\" gets no weights from the plan and is not listed \
         to keep its starting values"
    )]
    NotCovered {
        /// The trainable tensor.
        parameter: String,
    },
    /// A binding names a tensor the source does not hold.
    #[error("the source holds no tensor \"{source_name}\"")]
    UnknownSource {
        /// The name in the binding.
        source_name: String,
    },
    /// A tensor of the source is used by no binding.
    #[error("the tensor \"{source_name}\" of the source goes into no trainable tensor")]
    Unused {
        /// The name in the source.
        source_name: String,
    },
    /// The shape of a tensor of the source does not fit the trainable tensor it is bound
    /// to, in the layout the binding states.
    #[error(
        "the source holds \"{source_name}\" with shape {found:?}; for the trainable tensor \
         \"{parameter}\" it has to have the shape {expected:?} ({layout})"
    )]
    Shape {
        /// The name in the source.
        source_name: String,
        /// The trainable tensor.
        parameter: String,
        /// The shape in the source.
        found: Vec<usize>,
        /// The shape the source has to have.
        expected: Vec<usize>,
        /// The layout the binding states, in words.
        layout: &'static str,
    },
    /// A binding says a tensor is stored transposed, but it is no matrix.
    #[error(
        "the trainable tensor \"{parameter}\" has shape {shape:?}; only a matrix of two axes \
         can be stored transposed"
    )]
    NotAMatrix {
        /// The trainable tensor.
        parameter: String,
        /// Its shape.
        shape: Vec<usize>,
    },
    /// There is no memory for the numbers of a tensor of the source.
    #[error("there is no memory for the {bytes} bytes of \"{source_name}\": {reason}")]
    NoMemory {
        /// The name in the source.
        source_name: String,
        /// The bytes that were to be reserved.
        bytes: usize,
        /// What the allocator reported.
        reason: String,
    },
    /// The source could not read a tensor.
    #[error("the source could not read \"{source_name}\": {reason}")]
    Read {
        /// The name in the source.
        source_name: String,
        /// What the source reported.
        reason: String,
    },
    /// A tensor of the source holds a number that is not finite.
    #[error(
        "the source holds \"{source_name}\" with a number that is not finite at position \
         {position}"
    )]
    NotFinite {
        /// The name in the source.
        source_name: String,
        /// The position of the first such number, outermost axis first, as stored.
        position: usize,
    },
    /// A tensor of the source is written in a type this engine cannot read.
    #[error("the source holds \"{source_name}\" as {dtype} numbers, which this engine cannot read")]
    Type {
        /// The name in the source.
        source_name: String,
        /// The type, in words.
        dtype: String,
    },
    /// The source lists a tensor more than once, while it is to list each once.
    #[error("the source lists the tensor \"{source_name}\" more than once")]
    ListedTwice {
        /// The name in the source.
        source_name: String,
    },
    /// A binding names a tensor the source answers for but does not list among its
    /// tensors: the source contradicts itself.
    #[error(
        "the source answers for the tensor \"{source_name}\" but does not list it among its \
         tensors"
    )]
    NotListed {
        /// The name in the binding.
        source_name: String,
    },
    /// The device did not take a tensor.
    #[error("the device did not take the trainable tensor \"{parameter}\": {reason}")]
    Device {
        /// The trainable tensor.
        parameter: String,
        /// What the device reported.
        reason: String,
    },
}

impl ParameterError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Started { .. } => "EL-ENGINE-301",
            Self::UnknownParameter { .. } => "EL-ENGINE-302",
            Self::NamedTwice { .. } => "EL-ENGINE-303",
            Self::NotCovered { .. } => "EL-ENGINE-304",
            Self::UnknownSource { .. } => "EL-ENGINE-305",
            Self::Unused { .. } => "EL-ENGINE-306",
            Self::Shape { .. } => "EL-ENGINE-307",
            Self::NotAMatrix { .. } => "EL-ENGINE-308",
            Self::NoMemory { .. } => "EL-ENGINE-309",
            Self::Read { .. } => "EL-ENGINE-310",
            Self::NotFinite { .. } => "EL-ENGINE-311",
            Self::Device { .. } => "EL-ENGINE-312",
            Self::Type { .. } => "EL-ENGINE-313",
            Self::ListedTwice { .. } => "EL-ENGINE-314",
            Self::NotListed { .. } => "EL-ENGINE-315",
        }
    }

    /// The error of the interface, with this code at the end of the message.
    pub(crate) fn refused(&self) -> EngineError {
        EngineError::Parameters {
            reason: format!("{self} ({})", self.code()),
            cause: Some(self.code()),
        }
    }
}
