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
    FilterPoles, FilterTopology, FrequencyHz, LfoDestination, LfoId, MidiChannel, MidiNote,
    MidiVelocity, NoteStimulus, OscillatorId, OscillatorWaveform, ParameterSetting,
    PitchErrorCents, SampleRateHz, ScientificRole, SlopScope, UnitInterval,
};
pub use events::{CaptureEvent, CasePhase, NullReporter, Outcome, OutcomeStatus, Reporter};
pub use extraction::{
    CaptureExtractor, EXTRACTOR_ID, EXTRACTOR_REVISION, ExtractionError, ExtractionSummary,
    ExtractorDescriptor, OscillatorStaticExtractorV1, PitchExtraction, TIER_A_EXTRACTOR_ID,
    TIER_A_EXTRACTOR_REVISION, TierAExtractorV1, estimate_frequency, extract_pitch,
    resolve_extractor,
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
    ALL_PROTOCOL_IDS, AMP_ENV_SHAPE_V1_ID, AMP_ENV_SHAPE_V1_REVISION, AmpEnvShapeV1,
    CHAIN_LOOPBACK_V1_ID, CHAIN_LOOPBACK_V1_REVISION, CONTROL_LAW_CUTOFF_V1_ID,
    CONTROL_LAW_CUTOFF_V1_REVISION, CONTROL_LAW_PITCH_V1_ID, CONTROL_LAW_PITCH_V1_REVISION,
    CONTROL_LAW_RESONANCE_V1_ID, CONTROL_LAW_RESONANCE_V1_REVISION, CaptureProtocol,
    ChainLoopbackV1, ControlLawCutoffV1, ControlLawPitchV1, ControlLawResonanceV1,
    FILTER_ENV_SHAPE_V1_ID, FILTER_ENV_SHAPE_V1_REVISION, FilterEnvShapeV1, LFO_RATE_LAW_V1_ID,
    LFO_RATE_LAW_V1_REVISION, LfoRateLawV1, OSCILLATOR_PWM_STATIC_V1_ID,
    OSCILLATOR_PWM_STATIC_V1_REVISION, OSCILLATOR_STATIC_V1_ID, OSCILLATOR_STATIC_V1_REVISION,
    OscillatorPwmStaticV1, OscillatorStaticV1, ProtocolConfig, ProtocolDescriptor, ProtocolError,
    TIER_A_PROTOCOL_IDS, TargetCapabilities, default_config_for, registered_protocol_ids,
    resolve_protocol, scientific_role_for_note,
};
pub use targets::{
    AudioRequirements, OperatorConfirmer, OperatorSetupError, OperatorSetupStep, SettlePolicy,
    SkipOperatorConfirmer, StdinOperatorConfirmer, SynthTarget, TargetDescriptor, TargetError,
    build_target, confirm_target_setup, native_value_for, peak_v1, pro2_v1, prophet5_v1,
    resolve_target, resolve_target_audio_requirements, resolve_target_capabilities, rev2_v1,
};
pub use terminal::{ColorChoice, MemoryTerm, ReporterConfig, TerminalReporter};
