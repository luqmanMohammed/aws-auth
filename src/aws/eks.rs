use super::{ApiResult, app_name, runtime};
use aws_config::{BehaviorVersion, Region};
use aws_sdk_eks::Client as EksClient;
use aws_sdk_eks::operation::describe_cluster::{
    DescribeClusterError, DescribeClusterInput, DescribeClusterOutput,
};
use aws_sdk_ssooidc::config::Credentials;

pub trait EksApi {
    fn describe_cluster(
        &self,
        input: DescribeClusterInput,
    ) -> ApiResult<DescribeClusterOutput, DescribeClusterError>;
}

pub struct EksSdkAdapter {
    eks: EksClient,
}

impl EksSdkAdapter {
    pub fn new(region: Region, credentials: Credentials) -> Self {
        let _guard = runtime().enter();
        let config = aws_sdk_eks::Config::builder()
            .app_name(app_name())
            .behavior_version(BehaviorVersion::latest())
            .region(region)
            .credentials_provider(credentials)
            .build();
        let eks = EksClient::from_conf(config);
        Self { eks }
    }
}

impl EksApi for EksSdkAdapter {
    fn describe_cluster(
        &self,
        input: DescribeClusterInput,
    ) -> ApiResult<DescribeClusterOutput, DescribeClusterError> {
        runtime()
            .block_on(self.eks.describe_cluster().set_name(input.name).send())
            .map_err(Box::new)
    }
}
