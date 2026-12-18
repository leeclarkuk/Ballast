//! Structured errors and process exit statuses.

use std::path::PathBuf;

/// The result type used throughout Ballast.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Every error carries what failed and, where possible, how to correct it.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A file could not be read or written.
    #[error("{}: {action}: {source}", path.display())]
    Io {
        path: PathBuf,
        action: &'static str,
        #[source]
        source: std::io::Error,
    },

    /// An input exceeded an explicit limit.
    #[error("{what} exceeds the limit of {limit}")]
    LimitExceeded {
        what: String,
        limit: String,
        hint: String,
    },

    /// An input could not be parsed.
    #[error("{context}: {message}")]
    Parse {
        context: String,
        message: String,
        hint: Option<String>,
    },

    /// An input parsed but is not valid: unknown fields, bad values,
    /// inconsistent references.
    #[error("{context}: {message}")]
    Invalid {
        context: String,
        message: String,
        hint: Option<String>,
    },

    /// An engine could not complete its work.
    #[error("{0}")]
    Execution(String),

    /// The evidence available cannot support a decision.
    #[error("{0}")]
    InsufficientEvidence(String),
}

impl Error {
    /// Builds a parse error.
    pub fn parse(context: impl Into<String>, message: impl Into<String>) -> Self {
        Self::Parse {
            context: context.into(),
            message: message.into(),
            hint: None,
        }
    }

    /// Builds a validation error with a suggestion for fixing it.
    pub fn invalid(
        context: impl Into<String>,
        message: impl Into<String>,
        hint: impl Into<String>,
    ) -> Self {
        Self::Invalid {
            context: context.into(),
            message: message.into(),
            hint: Some(hint.into()),
        }
    }

    /// How to correct the error, when Ballast knows.
    pub fn hint(&self) -> Option<&str> {
        match self {
            Self::Io { action, .. } => Some(match *action {
                "cannot read" => "check that the path exists and is readable",
                _ => "check that the directory exists and is writable",
            }),
            Self::LimitExceeded { hint, .. } => Some(hint),
            Self::Parse { hint, .. } | Self::Invalid { hint, .. } => hint.as_deref(),
            Self::Execution(_) => None,
            Self::InsufficientEvidence(_) => Some(
                "record more runs, attach the missing evidence, or relax spec.evidence in the policy",
            ),
        }
    }

    /// The exit status this error should produce.
    pub fn exit_status(&self) -> ExitStatus {
        match self {
            // An input the user named cannot be read: a configuration
            // problem. Failing to write output is an execution failure.
            Self::Io { action, .. } if *action == "cannot read" => ExitStatus::InvalidConfiguration,
            Self::Io { .. } | Self::Execution(_) => ExitStatus::ExecutionFailure,
            Self::LimitExceeded { .. } | Self::Parse { .. } | Self::Invalid { .. } => {
                ExitStatus::InvalidConfiguration
            }
            Self::InsufficientEvidence(_) => ExitStatus::InsufficientEvidence,
        }
    }
}

/// Process exit statuses. These are a stable public interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExitStatus {
    /// Every policy passed (warnings allowed unless configured otherwise).
    Passed = 0,
    /// At least one policy failed.
    PolicyViolation = 1,
    /// Input or configuration was invalid.
    InvalidConfiguration = 2,
    /// Ballast could not complete its work.
    ExecutionFailure = 3,
    /// The evidence could not support a decision.
    InsufficientEvidence = 4,
}

impl ExitStatus {
    /// The numeric process exit code.
    pub fn code(self) -> u8 {
        self as u8
    }
}
