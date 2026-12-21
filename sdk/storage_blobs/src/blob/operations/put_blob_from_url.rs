use crate::{
    blob::{rfc1123_from_headers_optional, SourceContentMD5},
    prelude::*,
};
use azure_core::{headers::*, prelude::*, RequestId, Url};
use azure_storage::{headers::consistency_from_headers, ConsistencyCRC64, ConsistencyMD5};
use time::OffsetDateTime;

// Source customer-provided encryption key headers on `Put Blob From URL`
// require API version 2026-02-06. Override per-request so other operations
// keep using the SDK-wide default.
const PUT_BLOB_FROM_URL_VERSION: HeaderValue = HeaderValue::from_static("2026-02-06");

operation! {
    PutBlobFromUrl,
    client: BlobClient,
    source_url: Url,
    ?content_type: BlobContentType,
    ?content_encoding: BlobContentEncoding,
    ?content_language: BlobContentLanguage,
    ?content_disposition: BlobContentDisposition,
    ?metadata: Metadata,
    ?access_tier: AccessTier,
    ?tags: Tags,
    ?lease_id: LeaseId,
    ?encryption_key: CPKInfo,
    ?source_encryption_key: SourceCPKInfo,
    ?encryption_scope: EncryptionScope,
    ?if_modified_since: IfModifiedSinceCondition,
    ?if_match: IfMatchCondition,
    ?if_tags: IfTags,
    ?if_source_since: IfSourceModifiedSinceCondition,
    ?if_source_match: IfSourceMatchCondition,
    ?source_content_md5: SourceContentMD5
}

impl PutBlobFromUrlBuilder {
    pub fn into_future(mut self) -> PutBlobFromUrl {
        Box::pin(async move {
            let url = self.client.url()?;

            let mut headers = Headers::new();
            headers.insert(BLOB_TYPE, "BlockBlob");
            headers.insert(COPY_SOURCE, self.source_url.to_string());
            headers.add(self.content_type);
            headers.add(self.content_encoding);
            headers.add(self.content_language);
            headers.add(self.content_disposition);
            headers.add(self.tags);
            if let Some(metadata) = &self.metadata {
                for m in metadata.iter() {
                    headers.add(m);
                }
            }
            headers.add(self.access_tier);
            headers.add(self.lease_id);
            headers.add(self.encryption_key);
            headers.add(self.source_encryption_key);
            headers.add(self.encryption_scope);
            headers.add(self.if_modified_since);
            headers.add(self.if_match);
            headers.add(self.if_tags);
            headers.add(self.if_source_since);
            headers.add(self.if_source_match);
            headers.add(self.source_content_md5);

            let mut request =
                BlobClient::finalize_request(url, azure_core::Method::Put, headers, None)?;
            request.insert_header(VERSION, PUT_BLOB_FROM_URL_VERSION);

            let response = self.client.send(&mut self.context, &mut request).await?;
            PutBlobFromUrlResponse::from_headers(response.headers())
        })
    }
}

/// The parsed Put Blob From URL reply.
///
/// The blob is written once Azure returns a 2xx, so a missing header is not an
/// error and each field is `None` when its header is absent. A header that is
/// present but malformed is still an error.
#[derive(Debug, Clone)]
pub struct PutBlobFromUrlResponse {
    pub etag: Option<String>,
    pub last_modified: Option<OffsetDateTime>,
    pub content_md5: Option<ConsistencyMD5>,
    pub content_crc64: Option<ConsistencyCRC64>,
    pub request_id: Option<RequestId>,
    pub date: Option<OffsetDateTime>,
    pub request_server_encrypted: Option<bool>,
}

impl PutBlobFromUrlResponse {
    pub fn from_headers(headers: &Headers) -> azure_core::Result<PutBlobFromUrlResponse> {
        let (content_md5, content_crc64) = consistency_from_headers(headers)?;
        Ok(PutBlobFromUrlResponse {
            etag: headers.get_optional_string(&ETAG),
            last_modified: rfc1123_from_headers_optional(headers, &LAST_MODIFIED)?,
            content_md5,
            content_crc64,
            request_id: headers.get_optional_as(&REQUEST_ID)?,
            date: rfc1123_from_headers_optional(headers, &DATE)?,
            request_server_encrypted: headers.get_optional_as(&REQUEST_SERVER_ENCRYPTED)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clients::ClientBuilder;
    use azure_core::{
        BytesStream, Context, Policy, PolicyResult, Request, Response, StatusCode, TransportOptions,
    };
    use azure_storage::StorageCredentials;
    use bytes::Bytes;
    use std::sync::{Arc, Mutex};

    #[derive(Debug, Default)]
    struct CapturingTransport {
        captured: Mutex<Option<Request>>,
    }

    #[async_trait::async_trait]
    impl Policy for CapturingTransport {
        async fn send(
            &self,
            _ctx: &Context,
            request: &mut Request,
            _next: &[Arc<dyn Policy>],
        ) -> PolicyResult {
            *self.captured.lock().unwrap() = Some(request.clone());
            // Synthesize an empty 201 so the pipeline returns cleanly.
            let body: BytesStream = Bytes::new().into();
            Ok(Response::new(
                StatusCode::Created,
                Headers::new(),
                Box::pin(body),
            ))
        }
    }

    #[tokio::test]
    async fn put_blob_from_url_overrides_x_ms_version_to_2026_02_06() {
        let captor = Arc::new(CapturingTransport::default());
        let transport = TransportOptions::new_custom_policy(captor.clone());

        let creds = StorageCredentials::bearer_token("dummy".to_string());
        let blob = ClientBuilder::new("acct", creds)
            .transport(transport)
            .blob_client("container", "blob");

        let src: Url = "https://other.blob.core.windows.net/c/b".parse().unwrap();
        // The reply has no headers at all; it must still parse.
        let response = blob.put_blob_from_url(src).into_future().await.unwrap();
        assert!(response.etag.is_none() && response.request_server_encrypted.is_none());

        let captured = captor
            .captured
            .lock()
            .unwrap()
            .clone()
            .expect("transport policy never received a request");

        assert_eq!(
            captured.headers().get_optional_str(&VERSION),
            Some("2026-02-06"),
            "put_blob_from_url must send x-ms-version: 2026-02-06",
        );
    }

    #[test]
    fn parses_reply_with_and_without_each_header() {
        const ALL: [(&str, &str); 5] = [
            ("etag", "\"0x8DCF\""),
            ("last-modified", "Fri, 09 Oct 2026 10:00:00 GMT"),
            ("x-ms-request-id", "00000000-0000-0000-0000-000000000001"),
            ("date", "Fri, 09 Oct 2026 10:00:01 GMT"),
            ("x-ms-request-server-encrypted", "true"),
        ];
        let headers_without = |missing: &str| {
            let mut headers = Headers::new();
            for (name, value) in ALL {
                if name != missing {
                    headers.insert(HeaderName::from_static(name), value);
                }
            }
            headers
        };
        let full = PutBlobFromUrlResponse::from_headers(&headers_without("")).unwrap();
        assert!(full.etag.is_some() && full.last_modified.is_some() && full.date.is_some());
        assert!(full.request_id.is_some());
        assert_eq!(full.request_server_encrypted, Some(true));
        for (name, _) in ALL {
            PutBlobFromUrlResponse::from_headers(&headers_without(name))
                .unwrap_or_else(|e| panic!("reply without {name} failed to parse: {e}"));
        }
        let mut malformed = headers_without("");
        malformed.insert(REQUEST_SERVER_ENCRYPTED, "maybe");
        assert!(PutBlobFromUrlResponse::from_headers(&malformed).is_err());
    }
}
