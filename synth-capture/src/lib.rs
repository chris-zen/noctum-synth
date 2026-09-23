pub mod audio;
pub mod cli;
pub mod comparison;
pub mod doctor;
pub mod domain;
pub mod events;
pub mod extraction;
pub mod midi;
pub mod project;
pub mod protocols;
pub mod runner;
pub mod targets;
pub mod terminal;
pub mod validation;

pub use comparison::{ComparisonError, GapReport, compare_rev2_projects};
pub use doctor::{DoctorConfig, DoctorError, DoctorRecord, require_doctor_success, run_doctor};
pub use domain::{
    BipolarUnit, CaptureCase, CaseKind, CaseTags, DomainError, DurationSecs, EnvelopeSetting,
    FilterPoles, FilterTopology, FrequencyHz, LfoId, MidiChannel, MidiNote, MidiVelocity,
    NoteStimulus, OscillatorId, OscillatorWaveform, ParameterSetting, PitchErrorCents,
    SampleRateHz, ScientificRole, SlopScope, UnitInterval,
};
pub use events::{CaptureEvent, CasePhase, NullReporter, Outcome, OutcomeStatus, Reporter};
pub use extraction::{
    CaptureExtractor, EXTRACTOR_ID, EXTRACTOR_REVISION, ExtractionError, ExtractionSummary,
    ExtractorDescriptor, OscillatorStaticExtractorV1, PitchExtraction, estimate_frequency,
    extract_pitch, resolve_extractor,
};
pub use midi::{
    FakeMidiTransport, MidiError, MidiReceiver, MidiTransport, TranscriptTransport,
    list_midi_input_names, list_midi_output_names, midir_input::MidirInputTransport,
    receive_sysex_message,
};
pub use project::{
    CaptureProject, CaseStatus, EmulatorProvenance, NewProjectRequest, ProjectDocument,
    ProjectError, ProjectState, StatusReport, TargetMetadata, VerifyReport,
};
pub use protocols::{
    CaptureProtocol, OSCILLATOR_STATIC_V1_ID, OSCILLATOR_STATIC_V1_REVISION, OscillatorStaticV1,
    ProtocolConfig, ProtocolDescriptor, ProtocolError, TargetCapabilities, registered_protocol_ids,
    resolve_protocol, scientific_role_for_note,
};
pub use targets::{
    AudioRequirements, OperatorConfirmer, OperatorSetupError, OperatorSetupStep, SettlePolicy,
    SkipOperatorConfirmer, StdinOperatorConfirmer, SynthTarget, TargetDescriptor, TargetError,
    confirm_target_setup, pro2_v1, prophet5_v1, resolve_target, resolve_target_audio_requirements,
    resolve_target_capabilities, rev2_v1,
};
pub use terminal::{ColorChoice, MemoryTerm, ReporterConfig, TerminalReporter};
