use std::path::{Path, PathBuf};

use thiserror::Error;

use crate::{
    project::{CaptureProject, CaseStatus},
    protocols::ProtocolDescriptor,
};

pub mod analysis;
pub mod oscillation_line;
pub mod oscillator_static_v1;
pub mod protocol_suite_v1;
pub mod tier_a_v1;
pub use tier_a_v1::{TIER_A_EXTRACTOR_ID, TIER_A_EXTRACTOR_REVISION, TierAExtractorV1};
pub mod wav_reader;

pub use oscillator_static_v1::{
    EXTRACTOR_ID, EXTRACTOR_REVISION, HARMONICS, MAX_CYCLES, OscillatorStaticExtractorV1,
    PHASE_BINS, PitchExtraction, estimate_frequency, extract_pitch,
};

pub(crate) fn ensure_project_complete(project: &CaptureProject) -> Result<(), ExtractionError> {
    let report = project
        .verify()
        .map_err(|err| ExtractionError::Io(err.to_string()))?;
    if !report.ok {
        let message = report
            .issues
            .iter()
            .map(|issue| {
                format!(
                    "{}{}",
                    issue
                        .case_id
                        .as_ref()
                        .map(|id| format!("{id}: "))
                        .unwrap_or_default(),
                    issue.message
                )
            })
            .collect::<Vec<_>>()
            .join("; ");
        return Err(ExtractionError::Incomplete(message));
    }
    for case in &project.document().cases {
        let entry = project
            .state()
            .cases
            .get(&case.id)
            .ok_or_else(|| ExtractionError::Incomplete(case.id.clone()))?;
        if entry.status != CaseStatus::Complete {
            return Err(ExtractionError::Incomplete(format!(
                "case {} is {:?}",
                case.id, entry.status
            )));
        }
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtractorDescriptor {
    pub id: String,
    pub revision: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtractionSummary {
    pub project_id: String,
    pub output_dir: PathBuf,
    pub waveform_count: usize,
    pub note_count: usize,
    pub files: Vec<PathBuf>,
    pub extractor_fingerprint: String,
    pub scientific_fingerprint: String,
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ExtractionError {
    #[error("unsupported protocol `{0}`")]
    UnsupportedProtocol(String),
    #[error("project incomplete: {0}")]
    Incomplete(String),
    #[error("WAV checksum mismatch for `{case_id}`: expected {expected}, found {found}")]
    ChecksumMismatch {
        case_id: String,
        expected: String,
        found: String,
    },
    #[error("case `{case_id}`: {message}")]
    Case { case_id: String, message: String },
    #[error("wav error: {0}")]
    Wav(String),
    #[error("io error: {0}")]
    Io(String),
    #[error("{0}")]
    Message(String),
}

pub trait CaptureExtractor {
    fn descriptor(&self) -> ExtractorDescriptor;
    fn supports(&self, protocol: &ProtocolDescriptor) -> bool;
    fn extract(
        &self,
        project: &CaptureProject,
        output: &Path,
    ) -> Result<ExtractionSummary, ExtractionError>;
}

pub fn resolve_extractor(protocol: &ProtocolDescriptor) -> Option<Box<dyn CaptureExtractor>> {
    let oscillator_static = OscillatorStaticExtractorV1;
    if oscillator_static.supports(protocol) {
        return Some(Box::new(oscillator_static));
    }
    protocol_suite_v1::ProtocolSuiteExtractorV1::for_protocol(&protocol.id)
        .map(|extractor| Box::new(extractor) as Box<dyn CaptureExtractor>)
}

#[cfg(test)]
mod tests {
    use crate::{
        extraction::resolve_extractor,
        protocols::{
            OSCILLATOR_STATIC_V1_ID, OSCILLATOR_STATIC_V1_REVISION, ProtocolDescriptor,
            registered_protocol_ids,
        },
    };

    #[test]
    fn resolves_extractor_for_supported_protocol() {
        let protocol = ProtocolDescriptor {
            id: OSCILLATOR_STATIC_V1_ID.to_string(),
            revision: OSCILLATOR_STATIC_V1_REVISION.to_string(),
        };
        let extractor = resolve_extractor(&protocol).expect("extractor");
        assert_eq!(extractor.descriptor().id, OSCILLATOR_STATIC_V1_ID);
    }

    #[test]
    fn rejects_unknown_protocol() {
        let protocol = ProtocolDescriptor {
            id: "control-law-pitch-v2".to_string(),
            revision: "control-law-pitch-v2".to_string(),
        };
        assert!(resolve_extractor(&protocol).is_none());
    }

    #[test]
    fn every_registered_protocol_has_an_extractor() {
        for id in registered_protocol_ids() {
            let protocol = ProtocolDescriptor {
                id: id.to_string(),
                revision: id.to_string(),
            };
            assert!(
                resolve_extractor(&protocol).is_some(),
                "missing extractor for {id}"
            );
        }
    }
}
