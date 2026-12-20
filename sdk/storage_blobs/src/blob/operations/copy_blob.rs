use crate::{
    blob::{copy_status_from_headers_optional, rfc1123_from_headers_optional, CopyStatus},
    prelude::*,
};
use azure_core::{headers::*, prelude::*, RequestId, Url};
use azure_storage::{headers::COPY_ID, CopyId};
use time::OffsetDateTime;

operation! {
    CopyBlob,
    client: BlobClient,
    source_url: Url,
    ?metadata: Metadata,
    ?if_sequence_number: IfSequenceNumber,
    ?if_modified_since: IfModifiedSinceCondition,
    ?if_match: IfMatchCondition,
    ?if_tags: IfTags,
    ?access_tier: AccessTier,
    ?lease_id: LeaseId,
    ?if_source_since: IfSourceModifiedSinceCondition,
    ?if_source_match: IfSourceMatchCondition,
    ?source_lease_id: SourceLeaseId,
    ?rehydrate_priority: RehydratePriority
}

impl CopyBlobBuilder {
    pub fn into_future(mut self) -> CopyBlob {
        Box::pin(async move {
            let url = self.client.url()?;

            let mut headers = Headers::new();
            headers.insert(COPY_SOURCE, self.source_url.as_str().to_owned());
            if let Some(metadata) = &self.metadata {
                for m in metadata.iter() {
                    headers.add(m);
                }
            }
            headers.add(self.if_sequence_number);
            headers.add(self.if_modified_since);
            headers.add(self.if_match);
            headers.add(self.access_tier);
            headers.add(self.lease_id);
            headers.add(self.if_source_since);
            headers.add(self.if_source_match);
            headers.add(self.source_lease_id);
            headers.add(
                self.rehydrate_priority
                    .unwrap_or(RehydratePriority::Standard),
            );

            let mut request =
                BlobClient::finalize_request(url, azure_core::Method::Put, headers, None)?;

            let response = self.client.send(&mut self.context, &mut request).await?;

            (response.headers()).try_into()
        })
    }
}

/// The parsed Copy Blob reply.
///
/// Every field is optional: Azure has accepted the copy once it returns a 2xx,
/// so a missing header must not turn that into an error. Prod replies have
/// been seen without `Server`. A missing `copy_status` means the caller
/// should read it from Get Blob Properties, which is authoritative anyway.
/// A header that is present but malformed is still an error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopyBlobResponse {
    pub etag: Option<String>,
    pub last_modified: Option<OffsetDateTime>,
    pub request_id: Option<RequestId>,
    pub version: Option<String>,
    pub server: Option<String>,
    pub date: Option<OffsetDateTime>,
    pub copy_id: Option<CopyId>,
    pub copy_status: Option<CopyStatus>,
}

impl TryFrom<&Headers> for CopyBlobResponse {
    type Error = azure_core::Error;

    fn try_from(headers: &Headers) -> azure_core::Result<Self> {
        Ok(Self {
            etag: headers.get_optional_string(&ETAG),
            last_modified: rfc1123_from_headers_optional(headers, &LAST_MODIFIED)?,
            request_id: headers.get_optional_as(&REQUEST_ID)?,
            version: headers.get_optional_string(&VERSION),
            server: headers.get_optional_string(&SERVER),
            date: rfc1123_from_headers_optional(headers, &DATE)?,
            copy_id: headers.get_optional_as(&COPY_ID)?,
            copy_status: copy_status_from_headers_optional(headers)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [(&str, &str); 8] = [
        ("etag", "\"0x8DCF\""),
        ("last-modified", "Fri, 09 Oct 2026 10:00:00 GMT"),
        ("x-ms-request-id", "00000000-0000-0000-0000-000000000001"),
        ("x-ms-version", "2026-02-06"),
        ("server", "Windows-Azure-Blob/1.0"),
        ("date", "Fri, 09 Oct 2026 10:00:01 GMT"),
        ("x-ms-copy-id", "00000000-0000-0000-0000-000000000002"),
        ("x-ms-copy-status", "pending"),
    ];

    fn headers_without(missing: &[&str]) -> Headers {
        let mut headers = Headers::new();
        for (name, value) in ALL {
            if !missing.contains(&name) {
                headers.insert(HeaderName::from_static(name), value);
            }
        }
        headers
    }

    #[test]
    fn parses_full_reply() {
        let response = CopyBlobResponse::try_from(&headers_without(&[])).unwrap();
        assert_eq!(response.server.as_deref(), Some("Windows-Azure-Blob/1.0"));
        assert_eq!(response.copy_status, Some(CopyStatus::Pending));
        assert_eq!(
            response.copy_id.unwrap().to_string(),
            "00000000-0000-0000-0000-000000000002"
        );
        assert!(response.etag.is_some());
        assert!(response.last_modified.is_some());
        assert!(response.request_id.is_some());
        assert!(response.version.is_some());
        assert!(response.date.is_some());
    }

    /// The prod reply that failed: Azure accepted the copy but sent no `Server`.
    #[test]
    fn parses_reply_without_server() {
        let response = CopyBlobResponse::try_from(&headers_without(&["server"])).unwrap();
        assert_eq!(response.server, None);
        assert_eq!(response.copy_status, Some(CopyStatus::Pending));
    }

    #[test]
    fn parses_reply_without_each_header() {
        for (name, _) in ALL {
            let response = CopyBlobResponse::try_from(&headers_without(&[name]))
                .unwrap_or_else(|e| panic!("reply without {name} failed to parse: {e}"));
            let full = CopyBlobResponse::try_from(&headers_without(&[])).unwrap();
            assert_ne!(response, full, "{name} should be None");
        }
        let names: Vec<_> = ALL.iter().map(|(name, _)| *name).collect();
        let empty = CopyBlobResponse::try_from(&headers_without(&names)).unwrap();
        assert_eq!(empty.copy_status, None);
        assert_eq!(empty.server, None);
    }

    #[test]
    fn malformed_header_is_still_an_error() {
        let mut headers = headers_without(&[]);
        headers.insert(COPY_STATUS, "not-a-status");
        assert!(CopyBlobResponse::try_from(&headers).is_err());
        let mut headers = headers_without(&[]);
        headers.insert(DATE, "yesterday");
        assert!(CopyBlobResponse::try_from(&headers).is_err());
    }
}
