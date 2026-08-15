use crate::protocols::{
    CaptureProtocol, ProtocolConfig, ProtocolDescriptor, ProtocolError, TargetCapabilities,
    amp_env_shape_v1::build_envelope_cases, base_config,
};

pub const FILTER_ENV_SHAPE_V1_ID: &str = "filter-env-shape-v1";
pub const FILTER_ENV_SHAPE_V1_REVISION: &str = "filter-env-shape-v1";

#[derive(Clone, Debug, Default)]
pub struct FilterEnvShapeV1;

impl FilterEnvShapeV1 {
    pub fn default_config(
        target_revision: impl Into<String>,
    ) -> Result<ProtocolConfig, ProtocolError> {
        base_config(target_revision, "filter-env-shape-order-v1", 8.0)
    }
}

impl CaptureProtocol for FilterEnvShapeV1 {
    fn descriptor(&self) -> ProtocolDescriptor {
        ProtocolDescriptor {
            id: FILTER_ENV_SHAPE_V1_ID.to_string(),
            revision: FILTER_ENV_SHAPE_V1_REVISION.to_string(),
        }
    }

    fn validate_target(&self, capabilities: &TargetCapabilities) -> Result<(), ProtocolError> {
        if !capabilities.filter_envelope_control {
            return Err(ProtocolError::MissingCapability("filter envelope control"));
        }
        Ok(())
    }

    fn build_cases(
        &self,
        config: &ProtocolConfig,
    ) -> Result<Vec<crate::domain::CaptureCase>, ProtocolError> {
        build_envelope_cases(config, true)
    }
}

#[cfg(test)]
mod tests {
    use crate::protocols::{CaptureProtocol, FilterEnvShapeV1};

    #[test]
    fn builds_four_filter_stage_grids() {
        let config = FilterEnvShapeV1::default_config("target-v1").unwrap();
        let cases = FilterEnvShapeV1.build_cases(&config).unwrap();
        assert_eq!(cases.len(), 68);
        assert!(
            cases
                .iter()
                .all(|case| case.id.starts_with("filter-env-shape-v1/"))
        );
    }
}
