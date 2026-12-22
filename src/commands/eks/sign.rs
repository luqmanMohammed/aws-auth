use crate::common::ClusterName;
use aws_config::Region;
use aws_sdk_ssooidc::config::Credentials;
use aws_sigv4::http_request::{
    self, SignableRequest, SignatureLocation, SigningError, SigningParams, SigningSettings,
};
use aws_sigv4::sign;
use aws_smithy_runtime_api::client::identity::Identity;
use base64::{Engine, engine::general_purpose::URL_SAFE};
use http::Request;
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::SystemTime;

const K8S_AWS_ID_HEADER: &str = "x-k8s-aws-id";
const TOKEN_PREFIX: &str = "k8s-aws-v1";
const DEFAULT_EXPIRY: SignedDuration = SignedDuration::from_secs(860);

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Error resolving SSO credentials: {0}")]
    FailedToSign(#[from] SigningError),
    #[error("Invalid EKS Auth request parameters: {0}")]
    InvalidRequest(#[from] http::Error),
}

pub const DEFAULT_EXEC_CREDENTIALS_KIND: &str = "ExecCredential";
pub const DEFAULT_EXEC_CREDENTIALS_API_VERSION: &str = "client.authentication.k8s.io/v1beta1";

#[derive(Debug, Deserialize, Serialize)]
pub struct K8sExecCredentialsStatus {
    #[serde(rename = "expirationTimestamp")]
    pub expiration_timestamp: Timestamp,
    pub token: String,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct K8sExecCredentials {
    pub kind: String,
    #[serde(rename = "apiVersion")]
    pub api_version: String,
    pub spec: HashMap<String, serde_json::Value>,
    pub status: K8sExecCredentialsStatus,
}

pub type Result<T> = std::result::Result<T, Error>;

pub fn generate_eks_token(
    credentials: &Credentials,
    region: &Region,
    cluster_name: &ClusterName,
    expires_in: Option<&SignedDuration>,
) -> Result<K8sExecCredentials> {
    let expires_in = expires_in.unwrap_or(&DEFAULT_EXPIRY);
    let token_expiry = Timestamp::now() + *expires_in;
    let credential_expiry = credentials
        .expiry()
        .and_then(|expiry| Timestamp::try_from(expiry).ok())
        .map_or(token_expiry, |expiry| expiry.min(token_expiry));

    let mut settings = SigningSettings::default();
    settings.expires_in = Some((*expires_in).try_into().unwrap_or_default());
    settings.signature_location = SignatureLocation::QueryParams;

    let identity = &Identity::from(credentials.to_owned());
    let region = region.to_string();

    let params = sign::v4::SigningParams::builder()
        .identity(identity)
        .region(&region)
        .name("sts")
        .time(SystemTime::now())
        .settings(settings)
        .build()
        .expect("there should not be any build errors");

    let uri =
        format!("https://sts.{region}.amazonaws.com/?Action=GetCallerIdentity&Version=2011-06-15");

    let request = SignableRequest::new(
        "GET",
        &uri,
        vec![(K8S_AWS_ID_HEADER, cluster_name.as_str())].into_iter(),
        aws_sigv4::http_request::SignableBody::Bytes(&[]),
    )?;

    let (signing_instruction, _) =
        http_request::sign(request, &SigningParams::V4(params))?.into_parts();

    let mut request = Request::builder().uri(&uri).body(())?;

    signing_instruction.apply_to_request_http1x(&mut request);
    let encoded_url = URL_SAFE.encode(request.uri().to_string().into_bytes());

    Ok(K8sExecCredentials {
        kind: DEFAULT_EXEC_CREDENTIALS_KIND.to_string(),
        api_version: DEFAULT_EXEC_CREDENTIALS_API_VERSION.to_string(),
        spec: HashMap::new(),
        status: K8sExecCredentialsStatus {
            expiration_timestamp: credential_expiry,
            token: format!("{}.{}", TOKEN_PREFIX, encoded_url.trim_end_matches('=')),
        },
    })
}
