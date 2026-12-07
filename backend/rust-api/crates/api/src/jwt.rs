//! Mint và verify JWT — claims giữ nguyên với Nest (`auth.service.ts`):
//! access token 1 ngày (`JwtModule` signOptions), refresh token 7 ngày,
//! refresh payload có `type: 'refresh'` và `tenant_id`.
//
use chrono::Utc;
use domain::Claims;
use jsonwebtoken::{decode, encode, Algorithm, DecodingKey, EncodingKey, Header, Validation};

/// NestJS `JwtModule.register({ signOptions: { expiresIn: '1d' } })`.
pub const ACCESS_TOKEN_TTL_SECS: i64 = 86_400;
/// NestJS `jwtService.sign({...}, { expiresIn: '7d' })`.
pub const REFRESH_TOKEN_TTL_SECS: i64 = 7 * 86_400;

/// Sign access token từ claims đã xác định. `iat`/`exp` được ghi mới cho
/// token này (domain::Claims yêu cầu cả hai).
pub fn sign_access(claims: &Claims, secret: &str) -> anyhow::Result<String> {
    sign_access_with_ttl(claims, secret, ACCESS_TOKEN_TTL_SECS)
}

/// Ký access token với TTL tuỳ chọn — route `refresh-token` cũ của Nest ký 15
/// phút, không phải 1 ngày.
pub fn sign_access_with_ttl(
    claims: &Claims,
    secret: &str,
    ttl_secs: i64,
) -> anyhow::Result<String> {
    let now = Utc::now().timestamp();
    let mut payload = claims.clone();
    payload.iat = now as usize;
    payload.exp = (now + ttl_secs) as usize;

    let token = encode(
        &Header::new(Algorithm::HS256),
        &payload,
        &EncodingKey::from_secret(secret.as_bytes()),
    )?;
    Ok(token)
}

/// Verify access token (JWT người dùng). Dùng cho nhóm route tự xác thực
/// ngoài middleware `authenticate` (vd AI service nhận cả JWT lẫn `AI_API_KEY`).
pub fn verify_access(token: &str, secret: &str) -> anyhow::Result<Claims> {
    let mut validation = Validation::new(Algorithm::HS256);
    validation.validate_exp = true;
    validation.leeway = 5;
    let decoded = decode::<Claims>(
        token,
        &DecodingKey::from_secret(secret.as_bytes()),
        &validation,
    )?;
    Ok(decoded.claims)
}

/// Payload của refresh token: `{ sub, type: 'refresh', tenant_id, iat, exp }`.
/// Khớp `refreshSession` trong Nest.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct RefreshPayload {
    pub sub: String,
    #[serde(rename = "type")]
    pub typ: String,
    pub tenant_id: String,
    pub iat: usize,
    pub exp: usize,
}

pub fn sign_refresh(sub: &str, tenant_id: &str, secret: &str) -> anyhow::Result<String> {
    let now = Utc::now().timestamp() as usize;
    let payload = RefreshPayload {
        sub: sub.to_string(),
        typ: "refresh".to_string(),
        tenant_id: tenant_id.to_string(),
        iat: now,
        exp: now + REFRESH_TOKEN_TTL_SECS as usize,
    };

    let token = encode(
        &Header::new(Algorithm::HS256),
        &payload,
        &EncodingKey::from_secret(secret.as_bytes()),
    )?;
    Ok(token)
}

/// Refresh token của super admin (platform scope): `{ sub, type, scope, iat, exp }`.
/// Khớp `refreshAdminSession` trong Nest — không có `tenant_id`.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct PlatformRefreshPayload {
    pub sub: String,
    #[serde(rename = "type")]
    pub typ: String,
    #[serde(default)]
    pub scope: String,
    pub iat: usize,
    pub exp: usize,
}

pub fn sign_platform_refresh(sub: &str, secret: &str) -> anyhow::Result<String> {
    let now = Utc::now().timestamp() as usize;
    let payload = PlatformRefreshPayload {
        sub: sub.to_string(),
        typ: "refresh".to_string(),
        scope: "platform".to_string(),
        iat: now,
        exp: now + REFRESH_TOKEN_TTL_SECS as usize,
    };

    Ok(encode(
        &Header::new(Algorithm::HS256),
        &payload,
        &EncodingKey::from_secret(secret.as_bytes()),
    )?)
}

pub fn verify_platform_refresh(
    token: &str,
    secret: &str,
) -> anyhow::Result<PlatformRefreshPayload> {
    let mut validation = Validation::new(Algorithm::HS256);
    validation.validate_exp = true;

    let data = decode::<PlatformRefreshPayload>(
        token,
        &DecodingKey::from_secret(secret.as_bytes()),
        &validation,
    )?;
    Ok(data.claims)
}

/// Verify refresh token: kiểm `exp` và trả payload. Sai mọi cách ⇒ lỗi.
pub fn verify_refresh(token: &str, secret: &str) -> anyhow::Result<RefreshPayload> {
    let mut validation = Validation::new(Algorithm::HS256);
    validation.validate_exp = true;

    let data = decode::<RefreshPayload>(
        token,
        &DecodingKey::from_secret(secret.as_bytes()),
        &validation,
    )?;
    Ok(data.claims)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secret() -> String {
        "test-secret-must-be-at-least-32-chars-long".to_string()
    }

    #[test]
    fn access_token_carries_permissions_and_lifetimes() {
        let claims = Claims {
            sub: "user-1".into(),
            email: "lan@demo.vn".into(),
            role: "TENANT_ADMIN".into(),
            tenant_id: "tenant-7".into(),
            tenant_slug: "demo_logistics_vn".into(),
            schema_name: "demo_logistics_vn".into(),
            roles: vec!["TENANT_ADMIN".into()],
            permissions: vec!["orders:read".into(), "trips:dispatch".into()],
            iat: 0,
            exp: 0,
        };

        let token = sign_access(&claims, &secret()).expect("sign");
        let data = decode::<Claims>(
            &token,
            &DecodingKey::from_secret(secret().as_bytes()),
            &Validation::new(Algorithm::HS256),
        )
        .expect("verify with same secret");

        assert_eq!(data.claims.sub, "user-1");
        assert_eq!(data.claims.role, "TENANT_ADMIN");
        assert!(data.claims.permissions.contains(&"orders:read".to_string()));
        assert!(data.claims.exp > data.claims.iat);
        assert!(data.claims.exp - data.claims.iat <= ACCESS_TOKEN_TTL_SECS as usize + 5);
    }

    #[test]
    fn refresh_token_roundtrip_and_type_claim() {
        let token = sign_refresh("user-1", "tenant-7", &secret()).expect("sign refresh");
        let payload = verify_refresh(&token, &secret()).expect("verify refresh");

        assert_eq!(payload.sub, "user-1");
        assert_eq!(payload.tenant_id, "tenant-7");
        assert_eq!(payload.typ, "refresh");
        assert!(payload.exp > payload.iat);
    }

    #[test]
    fn refresh_token_with_wrong_secret_is_rejected() {
        let token = sign_refresh("user-1", "tenant-7", &secret()).expect("sign refresh");
        assert!(verify_refresh(&token, "a-different-secret-32-chars-long!!!").is_err());
    }

    #[test]
    fn expired_token_is_rejected() {
        let mut validation = Validation::new(Algorithm::HS256);
        validation.validate_exp = true;

        // Token có exp trong quá khứ. Phải ký trực tiếp bằng `encode`:
        // `sign_access` luôn ghi đè iat/exp thành "bây giờ + 1 ngày", nên nó
        // không tạo được token hết hạn.
        let claims = Claims {
            sub: "user-1".into(),
            email: "a@b.c".into(),
            role: "DRIVER".into(),
            tenant_id: "t".into(),
            tenant_slug: "t".into(),
            schema_name: "t".into(),
            roles: vec![],
            permissions: vec![],
            iat: 1,
            exp: 2,
        };
        let token = encode(
            &Header::new(Algorithm::HS256),
            &claims,
            &EncodingKey::from_secret(secret().as_bytes()),
        )
        .expect("sign expired");
        // Không đặt leeway: token hết hạn phải bị từ chối ngay. Nếu test này
        // fail nghĩa là đang có leeway che mất token hết hạn.
        assert!(decode::<Claims>(
            &token,
            &DecodingKey::from_secret(secret().as_bytes()),
            &validation,
        )
        .is_err());
    }
}
