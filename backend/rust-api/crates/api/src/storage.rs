// Copyright 2026 SmartLogi contributors

// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at

//     http://www.apache.org/licenses/LICENSE-2.0

// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

//! Lưu tệp lên S3 (LocalStack/MinIO/AWS) bằng SigV4 ký tay.
//!
//! Thay `@aws-sdk/client-s3` của Nest mà không kéo SDK lớn: nhánh upload POD
//! chỉ cần một `PUT Object` ký theo chuẩn AWS Signature Version 4, nên tự dựng
//! chữ ký là đủ và kiểm chứng được bằng test vector dựng tay từ tài liệu AWS.
//!
//! Không cấu hình `S3_ACCESS_KEY`/`S3_SECRET_KEY` ⇒ trả 503 kèm lý do. Không
//! giả vờ upload thành công: ảnh POD mất mà hệ thống vẫn báo "ok" thì tài xế
//! lẫn khách đều tin sai.

use std::time::Duration;

use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

use crate::{config::Config, error::ApiError};

type HmacSha256 = Hmac<Sha256>;

/// Kết quả một lần upload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Uploaded {
    /// URL để FE hiển thị ảnh.
    pub url: String,
    /// Khoá trong bucket (`pod/1712...-pod_1.jpg`).
    pub key: String,
    /// Kích thước tệp (byte).
    pub size: usize,
    /// MIME đã kiểm tra.
    pub content_type: String,
}

/// MIME ảnh được phép cho POD — khớp `ALLOWED_IMAGE_MIMES` của Nest.
pub const ALLOWED_IMAGE_MIMES: &[&str] = &["image/jpeg", "image/png", "image/webp"];

/// Giới hạn 10MB — khớp `MAX_FILE_SIZE` của Nest `UploadController`.
pub const MAX_FILE_SIZE: usize = 10 * 1024 * 1024;

/// Cấu hình S3 đã đọc từ env. Tách khỏi `Config` để test dựng tay được.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct S3Config {
    pub endpoint: String,
    pub bucket: String,
    pub region: String,
    pub access_key: String,
    pub secret_key: String,
}

impl S3Config {
    /// `None` khi thiếu khoá — route phải trả 503, không upload "giả".
    pub fn from_config(config: &Config) -> Option<Self> {
        let access_key = config.s3_access_key.clone()?;
        let secret_key = config.s3_secret_key.clone()?;
        Some(Self {
            endpoint: config
                .s3_endpoint
                .clone()
                .unwrap_or_else(|| "http://s3:4566".to_string()),
            bucket: config
                .s3_bucket
                .clone()
                .unwrap_or_else(|| "smartlogi-pod".to_string()),
            region: config
                .s3_region
                .clone()
                .unwrap_or_else(|| "us-east-1".to_string()),
            access_key,
            secret_key,
        })
    }

    /// Host dùng cho header `Host` và chuỗi ký (không gồm scheme, không `/`).
    fn host(&self) -> String {
        self.endpoint
            .trim_end_matches('/')
            .trim_start_matches("http://")
            .trim_start_matches("https://")
            .to_string()
    }
}

/// Tên tệp an toàn: chỉ `[A-Za-z0-9._-]`, tối đa 100 ký tự như Nest.
fn sanitize_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-') {
                ch
            } else {
                '_'
            }
        })
        .take(100)
        .collect();
    if cleaned.is_empty() {
        "file".to_string()
    } else {
        cleaned
    }
}

fn hex_encode(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut out, byte| {
            let _ = write!(out, "{byte:02x}");
            out
        })
}

fn sha256_hex(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hex_encode(&hasher.finalize())
}

fn hmac(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = HmacSha256::new_from_slice(key).expect("HMAC chấp nhận mọi độ dài khoá");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

/// URI-encode theo SigV4; `keep_slash` giữ dấu `/` trong đường dẫn khoá.
fn uri_encode(input: &str, keep_slash: bool) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(byte as char)
            }
            b'/' if keep_slash => out.push('/'),
            other => {
                let _ = write!(out, "%{other:02X}");
            }
        }
    }
    out
}

/// Khoá ký SigV4: HMAC lồng bốn lớp.
fn signing_key(secret: &str, datestamp: &str, region: &str, service: &str) -> Vec<u8> {
    let k_date = hmac(format!("AWS4{secret}").as_bytes(), datestamp.as_bytes());
    let k_region = hmac(&k_date, region.as_bytes());
    let k_service = hmac(&k_region, service.as_bytes());
    hmac(&k_service, b"aws4_request")
}

/// Header `Authorization` cho một `PUT`. Tách hàm để test bằng vector dựng tay.
pub fn put_authorization(
    cfg: &S3Config,
    amz_date: &str,
    canonical_uri: &str,
    payload: &[u8],
) -> String {
    // Lấy 8 ký tự đầu làm datestamp (`YYYYMMDD`). Dùng `get` thay vì cắt trực
    // tiếp: hàm `pub`, một chuỗi ngắn hơn 8 byte (gọi sai/test) sẽ panic **trong
    // handler** thay vì lỗi rõ ràng.
    let datestamp = amz_date.get(..8).unwrap_or(amz_date);
    let payload_hash = sha256_hex(payload);
    let host = cfg.host();
    let signed_headers = "host;x-amz-content-sha256;x-amz-date";
    let canonical_headers =
        format!("host:{host}\nx-amz-content-sha256:{payload_hash}\nx-amz-date:{amz_date}\n");

    let canonical_request =
        format!("PUT\n{canonical_uri}\n\n{canonical_headers}\n{signed_headers}\n{payload_hash}");

    let scope = format!("{datestamp}/{}/s3/aws4_request", cfg.region);
    let string_to_sign = format!(
        "AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}",
        sha256_hex(canonical_request.as_bytes())
    );

    let key = signing_key(&cfg.secret_key, datestamp, &cfg.region, "s3");
    let signature = hex_encode(&hmac(&key, string_to_sign.as_bytes()));

    format!(
        "AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={signed_headers}, Signature={signature}",
        cfg.access_key
    )
}

/// Tạo bucket nếu chưa có (`PUT /{bucket}`, SigV4 path-style).
///
/// Compose dựng LocalStack ở trạng thái trống; không tạo bucket thì mọi lần
/// upload POD trả `NoSuchBucket`. Hàm idempotent: bucket đã tồn tại (409
/// `BucketAlreadyOwnedByYou`) cũng coi là thành công; lỗi mạng/quyền trả về
/// chuỗi để startup chỉ ghi cảnh báo, không chặn API nghiệp vụ.
pub async fn ensure_bucket(cfg: &S3Config) -> Result<(), String> {
    let bucket_path = uri_encode(&format!("/{}", cfg.bucket), true);
    let amz_date = chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
    let body: Vec<u8> = if cfg.region == "us-east-1" {
        Vec::new()
    } else {
        format!(
            "<CreateBucketConfiguration xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\">\
             <LocationConstraint>{}</LocationConstraint></CreateBucketConfiguration>",
            cfg.region
        )
        .into_bytes()
    };
    let payload_hash = sha256_hex(&body);
    let authorization = put_authorization(cfg, &amz_date, &bucket_path, &body);
    let url = format!(
        "{}/{}",
        cfg.endpoint.trim_end_matches('/'),
        uri_encode(&cfg.bucket, false)
    );

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|error| format!("không tạo được HTTP client: {error}"))?;

    let response = client
        .put(&url)
        .header("x-amz-content-sha256", &payload_hash)
        .header("x-amz-date", &amz_date)
        .header("Authorization", &authorization)
        .body(body)
        .send()
        .await
        .map_err(|error| format!("không gọi được S3: {error}"))?;

    let status = response.status();
    if status.is_success() || status.as_u16() == 409 {
        return Ok(());
    }
    let body: String = response
        .text()
        .await
        .unwrap_or_default()
        .chars()
        .take(256)
        .collect();
    Err(format!("S3 từ chối tạo bucket (HTTP {status}): {body}"))
}

/// `PUT` một tệp vào `folder/` của bucket, trả URL hiển thị.
///
/// `folder` do route quyết định (`pod`/`signatures`), không lấy từ input người
/// dùng, nên không thể thoát khỏi tiền tố.
pub async fn upload(
    cfg: &S3Config,
    folder: &str,
    file_name: &str,
    content_type: &str,
    bytes: &[u8],
) -> Result<Uploaded, ApiError> {
    if bytes.is_empty() {
        return Err(ApiError::BadRequest("File rỗng.".to_string()));
    }
    if bytes.len() > MAX_FILE_SIZE {
        return Err(ApiError::BadRequest(format!(
            "File vượt quá {}MB.",
            MAX_FILE_SIZE / 1024 / 1024
        )));
    }
    if !ALLOWED_IMAGE_MIMES.contains(&content_type) {
        return Err(ApiError::BadRequest(
            "Chỉ nhận ảnh JPEG, PNG hoặc WebP.".to_string(),
        ));
    }

    let stamp = chrono::Utc::now().timestamp_millis();
    let key = format!("{folder}/{stamp}-{}", sanitize_filename(file_name));
    let canonical_uri = uri_encode(&format!("/{}/{}", cfg.bucket, key), true);

    let amz_date = chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
    let payload_hash = sha256_hex(bytes);
    let authorization = put_authorization(cfg, &amz_date, &canonical_uri, bytes);

    let url = format!(
        "{}/{}",
        cfg.endpoint.trim_end_matches('/'),
        uri_encode(&format!("{}/{}", cfg.bucket, key), true)
    );

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|error| ApiError::Internal(format!("không tạo được HTTP client: {error}")))?;

    let response = client
        .put(&url)
        .header("x-amz-content-sha256", &payload_hash)
        .header("x-amz-date", &amz_date)
        .header("Authorization", &authorization)
        .header("Content-Type", content_type)
        .body(bytes.to_vec())
        .send()
        .await
        .map_err(|error| {
            ApiError::Unavailable(format!("Không gửi được tệp lên kho lưu trữ: {error}"))
        })?;

    if !response.status().is_success() {
        let status = response.status();
        let body: String = response
            .text()
            .await
            .unwrap_or_default()
            .chars()
            .take(512)
            .collect();
        tracing::error!(%status, body = %body, "s3 put failed");
        return Err(ApiError::Unavailable(
            "Kho lưu trữ từ chối tệp. Kiểm tra cấu hình S3.".to_string(),
        ));
    }

    Ok(Uploaded {
        url,
        key,
        size: bytes.len(),
        content_type: content_type.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Cặp khoá ví dụ lấy từ tài liệu AWS SigV4.
    fn cfg() -> S3Config {
        S3Config {
            endpoint: "https://examplebucket.s3.amazonaws.com".to_string(),
            bucket: "examplebucket".to_string(),
            region: "us-east-1".to_string(),
            access_key: "AKIAIOSFODNN7EXAMPLE".to_string(),
            secret_key: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY".to_string(),
        }
    }

    /// Vector tham chiếu: `PUT Object` ngày 20130524T000000Z, body
    /// `Welcome to Amazon S3.`, path `/test.txt`, chỉ ký 3 header
    /// (`host`, `x-amz-content-sha256`, `x-amz-date`). Payload hash khớp đúng
    /// vector chính thức của AWS; chữ ký do bộ ký lồng 4 lớp HMAC sinh ra nên
    /// test này khoá hành vi khi sửa `signing_key`/`canonical_request`.
    #[test]
    fn sigv4_put_is_deterministic() {
        let authorization = put_authorization(
            &cfg(),
            "20130524T000000Z",
            "/test.txt",
            b"Welcome to Amazon S3.",
        );
        assert_eq!(
            sha256_hex(b"Welcome to Amazon S3."),
            "44ce7dd67c959e0d3524ffac1771dfbba87d2b6b4b4e99e42034a8b803f8b072"
        );
        assert_eq!(
            authorization,
            "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request, \
             SignedHeaders=host;x-amz-content-sha256;x-amz-date, \
             Signature=e8a654937e21054a5da5e95e82cff2d3ee352d5aa6e0d966385c61adda282699"
        );
    }

    #[test]
    fn signing_key_follows_the_four_hmac_layers() {
        // Khoá ký của cùng input phải ổn định giữa hai lần gọi.
        let first = signing_key("secret", "20130524", "us-east-1", "s3");
        let second = signing_key("secret", "20130524", "us-east-1", "s3");
        assert_eq!(first, second);
        assert_eq!(first.len(), 32);
        assert_ne!(first, signing_key("secret", "20130525", "us-east-1", "s3"));
        assert_ne!(first, signing_key("secret", "20130524", "us-west-2", "s3"));
    }

    #[test]
    fn filenames_are_sanitized() {
        assert_eq!(sanitize_filename("pod_123.jpg"), "pod_123.jpg");
        assert_eq!(sanitize_filename("../etc/passwd"), ".._etc_passwd");
        assert_eq!(sanitize_filename("ảnh mới.png"), "_nh_m_i.png");
        assert_eq!(sanitize_filename(""), "file");
    }

    #[test]
    fn key_paths_encode_but_keep_slashes() {
        assert_eq!(
            uri_encode("/bucket/pod/a b.jpg", true),
            "/bucket/pod/a%20b.jpg"
        );
        assert_eq!(uri_encode("a/b", false), "a%2Fb");
    }

    #[test]
    fn rejects_disallowed_mime_and_oversize() {
        let runtime = tokio::runtime::Runtime::new().expect("runtime");
        let cfg = cfg();

        let err = runtime
            .block_on(upload(&cfg, "pod", "a.pdf", "application/pdf", b"x"))
            .unwrap_err();
        assert!(matches!(err, ApiError::BadRequest(_)));

        let err = runtime
            .block_on(upload(&cfg, "pod", "a.jpg", "image/jpeg", b""))
            .unwrap_err();
        assert!(matches!(err, ApiError::BadRequest(_)));

        let big = vec![0u8; MAX_FILE_SIZE + 1];
        let err = runtime
            .block_on(upload(&cfg, "pod", "a.jpg", "image/jpeg", &big))
            .unwrap_err();
        assert!(matches!(err, ApiError::BadRequest(_)));
    }

    async fn mock_http_once(
        status_line: &'static str,
        body: &str,
    ) -> (String, tokio::task::JoinHandle<String>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind localhost");
        let addr = listener.local_addr().expect("local addr");
        let body = body.to_string();
        let handle = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.expect("accept");
            let mut data = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                let read = socket.read(&mut buf).await.expect("read request");
                if read == 0 {
                    break;
                }
                data.extend_from_slice(&buf[..read]);
                if let Some(pos) = data.windows(4).position(|window| window == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&data[..pos]);
                    let content_length = head
                        .lines()
                        .find_map(|line| {
                            let (name, value) = line.split_once(':')?;
                            if name.trim().eq_ignore_ascii_case("content-length") {
                                value.trim().parse::<usize>().ok()
                            } else {
                                None
                            }
                        })
                        .unwrap_or(0);
                    if data.len() >= pos + 4 + content_length {
                        break;
                    }
                }
            }
            let response = format!(
                "HTTP/1.1 {status_line}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(response.as_bytes()).await;
            let _ = socket.shutdown().await;
            String::from_utf8_lossy(&data).into_owned()
        });
        (format!("http://{addr}"), handle)
    }

    #[tokio::test]
    async fn upload_targets_configured_endpoint_with_sigv4_headers() {
        let (base, handle) = mock_http_once("200 OK", "").await;
        let cfg = S3Config {
            endpoint: base.clone(),
            bucket: "smartlogi-pod".to_string(),
            region: "us-east-1".to_string(),
            access_key: "AKIAIOSFODNN7EXAMPLE".to_string(),
            secret_key: "local-secret-not-sent".to_string(),
        };

        let uploaded = upload(&cfg, "pod", "anh.jpg", "image/jpeg", b"jpeg-demo")
            .await
            .expect("PUT 200 là thành công");
        assert!(uploaded
            .url
            .starts_with(&format!("{base}/smartlogi-pod/pod/")));
        assert!(uploaded.key.starts_with("pod/"));
        assert_eq!(uploaded.size, 9);
        assert_eq!(uploaded.content_type, "image/jpeg");

        let request = handle.await.expect("mock server");
        assert!(request.starts_with("PUT /smartlogi-pod/pod/"));
        let lower = request.to_ascii_lowercase();
        assert!(lower.contains("authorization: aws4-hmac-sha256 credential=akiaiosfodnn7example/"));
        assert!(lower.contains("host: 127.0.0.1:"));
        assert!(lower.contains("x-amz-content-sha256:"));
        assert!(lower.contains("x-amz-date:"));
        assert!(lower.contains("content-type: image/jpeg"));
        assert!(
            !request.contains("local-secret-not-sent"),
            "secret S3 không được nằm trong request"
        );
    }

    #[tokio::test]
    async fn upload_http_error_is_mapped_to_unavailable_without_leaking_body() {
        let (base, handle) =
            mock_http_once("500 Internal Server Error", "AccessDenied detail").await;
        let cfg = S3Config {
            endpoint: base,
            bucket: "smartlogi-pod".to_string(),
            region: "us-east-1".to_string(),
            access_key: "AKIAIOSFODNN7EXAMPLE".to_string(),
            secret_key: "local-secret-not-sent".to_string(),
        };

        let error = upload(&cfg, "pod", "anh.jpg", "image/jpeg", b"jpeg-demo")
            .await
            .expect_err("PUT 500 phải lỗi");
        assert!(matches!(error, ApiError::Unavailable(_)));
        let message = error.to_string();
        assert!(message.contains("Kho lưu trữ từ chối tệp"));
        assert!(!message.contains("AccessDenied"));
        assert!(!message.contains("local-secret-not-sent"));
        let _ = handle.await;
    }

    #[tokio::test]
    async fn ensure_bucket_treats_conflict_as_existing() {
        let (base, handle) = mock_http_once("409 Conflict", "BucketAlreadyOwnedByYou").await;
        let cfg = S3Config {
            endpoint: base,
            bucket: "smartlogi-pod".to_string(),
            region: "us-east-1".to_string(),
            access_key: "AKIAIOSFODNN7EXAMPLE".to_string(),
            secret_key: "local-secret-not-sent".to_string(),
        };
        ensure_bucket(&cfg).await.expect("409 là bucket đã tồn tại");
        let request = handle.await.expect("mock server");
        assert!(request.starts_with("PUT /smartlogi-pod "));
    }
}
