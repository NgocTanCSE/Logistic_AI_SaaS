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

//! Kiểu thời gian đọc từ PostgreSQL.
//!
//! Schema do Prisma quản lý khai báo **mọi** cột thời gian là `timestamp`
//! (không kèm múi giờ — Prisma `DateTime` map sang `timestamp(3)`). Nest/Prisma
//! đọc ra `Date`, serialize thành ISO với `Z`.
//!
//! Code Rust trước đây decode bằng `DateTime<Utc>` (ánh xạ `TIMESTAMPTZ`), nên
//! mọi danh sách đọc từ DB thật trả 500:
//!
//! ```text
//! mismatched types; Rust type DateTime<Utc> (as SQL type TIMESTAMPTZ)
//! is not compatible with SQL type TIMESTAMP
//! ```
//!
//! Test cũ không bắt được vì chúng dựng router bằng `connect_lazy` và không
//! chạy câu SELECT nào trên dữ liệu thật.
//!
//! `DbTime` đọc được **cả hai** kiểu: cột `timestamp` lẫn `timestamptz` (dùng
//! khi ai đó thêm cột có múi giờ), và luôn quy về UTC khi serialize.

use chrono::{DateTime, NaiveDateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Một mốc thời gian đọc từ DB, luôn có nghĩa là UTC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct DbTime(pub DateTime<Utc>);

impl DbTime {
    pub fn now() -> Self {
        Self(Utc::now())
    }

    pub fn inner(self) -> DateTime<Utc> {
        self.0
    }

    /// Mili giây từ epoch — dùng tạo mã chạy (không dùng cho thời gian hiển thị).
    pub fn timestamp_millis(self) -> i64 {
        self.0.timestamp_millis()
    }

    /// Giây từ epoch UTC — dùng cho header chữ ký webhook.
    pub fn timestamp(self) -> i64 {
        self.0.timestamp()
    }

    /// RFC 3339 có **đủ** 3 chữ số mili giây (`...810Z`), khớp
    /// `Date.prototype.toISOString()` của Nest.
    ///
    /// `chrono` mặc định bỏ số 0 cuối (`...81Z`), nên phải chỉ định độ chính xác.
    /// RFC 3339 có mili giây — cùng dạng `to_string()` trả về.
    pub fn to_rfc3339(self) -> String {
        self.to_iso()
    }

    /// Định dạng tuỳ ý, ví dụ `%Y-%m-%d` để nhóm theo ngày.
    pub fn format(self, format: &str) -> String {
        self.0.format(format).to_string()
    }

    /// ISO 8601 có `Z`, đúng quy ước repo (`dd/MM/yyyy` chỉ là hiển thị).
    pub fn to_iso(self) -> String {
        self.0.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
    }
}

impl From<DateTime<Utc>> for DbTime {
    fn from(value: DateTime<Utc>) -> Self {
        Self(value)
    }
}

impl From<NaiveDateTime> for DbTime {
    fn from(value: NaiveDateTime) -> Self {
        Self(value.and_utc())
    }
}

impl From<DbTime> for DateTime<Utc> {
    fn from(value: DbTime) -> Self {
        value.0
    }
}

impl std::ops::Add<chrono::TimeDelta> for DbTime {
    type Output = DbTime;

    fn add(self, rhs: chrono::TimeDelta) -> Self::Output {
        Self(self.0 + rhs)
    }
}

impl std::ops::Sub<chrono::TimeDelta> for DbTime {
    type Output = DbTime;

    fn sub(self, rhs: chrono::TimeDelta) -> Self::Output {
        Self(self.0 - rhs)
    }
}

/// Chênh lệch giữa hai mốc — dùng cho so hạn token.
impl std::ops::Sub<DbTime> for DbTime {
    type Output = chrono::TimeDelta;

    fn sub(self, rhs: DbTime) -> Self::Output {
        self.0 - rhs.0
    }
}

impl std::fmt::Display for DbTime {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.to_iso())
    }
}

impl Serialize for DbTime {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_iso())
    }
}

impl<'de> Deserialize<'de> for DbTime {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        let parsed = DateTime::parse_from_rfc3339(&raw)
            .map(|value| value.with_timezone(&Utc))
            .map_err(serde::de::Error::custom)?;
        Ok(Self(parsed))
    }
}

/// Đọc tham số cột `timestamp`. Cột có/không có múi giờ đều nhận.
///
/// `sqlx` từ chối decode `DateTime<Utc>` từ `TIMESTAMP`, nên phải thử
/// `NaiveDateTime` trước rồi mới tới `DateTime<Utc>`.
impl<'r> sqlx::Decode<'r, sqlx::Postgres> for DbTime {
    fn decode(
        value: sqlx::postgres::PgValueRef<'r>,
    ) -> Result<Self, Box<dyn std::error::Error + 'static + Send + Sync>> {
        use sqlx::{TypeInfo, ValueRef};

        if value.is_null() {
            return Err(Box::new(sqlx::Error::Decode(
                "DbTime: cột NULL phải đọc bằng Option<DbTime>".into(),
            )));
        }

        // Prisma map `DateTime` sang `timestamp` (không múi giờ) nên đây là
        // đường đi chính. `timestamptz` vẫn nhận để chịu được cột thêm sau.
        if value.type_info().name() == "TIMESTAMP" {
            let naive = <NaiveDateTime as sqlx::Decode<sqlx::Postgres>>::decode(value)?;
            return Ok(Self(naive.and_utc()));
        }

        let with_zone = <DateTime<Utc> as sqlx::Decode<sqlx::Postgres>>::decode(value)?;
        Ok(Self(with_zone))
    }
}

/// Số nguyên đọc từ cột `INT2`/`INT4`/`INT8` bất kỳ.
///
/// Prisma khai `Int` là `integer` (INT4) nhưng code Rust khai `i64` (INT8) ở
/// nhiều chỗ, nên `SELECT ... FROM inventory` trả 500 dù dữ liệu tốt. Kiểu này
/// đọc cả ba bề rộng và luôn trả `i64`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct DbInt(pub i64);

impl From<i64> for DbInt {
    fn from(value: i64) -> Self {
        Self(value)
    }
}

impl From<DbInt> for i64 {
    fn from(value: DbInt) -> Self {
        value.0
    }
}

impl<'r> sqlx::Decode<'r, sqlx::Postgres> for DbInt {
    fn decode(
        value: sqlx::postgres::PgValueRef<'r>,
    ) -> Result<Self, Box<dyn std::error::Error + 'static + Send + Sync>> {
        use sqlx::{TypeInfo, ValueRef};

        if value.is_null() {
            return Err(Box::new(sqlx::Error::Decode(
                "DbInt: cột NULL phải đọc bằng Option<DbInt>".into(),
            )));
        }

        match value.type_info().name() {
            "INT2" => {
                let number = <i16 as sqlx::Decode<sqlx::Postgres>>::decode(value)?;
                Ok(Self(i64::from(number)))
            }
            "INT4" => {
                let number = <i32 as sqlx::Decode<sqlx::Postgres>>::decode(value)?;
                Ok(Self(i64::from(number)))
            }
            _ => {
                let number = <i64 as sqlx::Decode<sqlx::Postgres>>::decode(value)?;
                Ok(Self(number))
            }
        }
    }
}

impl sqlx::Type<sqlx::Postgres> for DbInt {
    fn type_info() -> sqlx::postgres::PgTypeInfo {
        <i64 as sqlx::Type<sqlx::Postgres>>::type_info()
    }

    fn compatible(ty: &sqlx::postgres::PgTypeInfo) -> bool {
        <i64 as sqlx::Type<sqlx::Postgres>>::compatible(ty)
            || <i32 as sqlx::Type<sqlx::Postgres>>::compatible(ty)
            || <i16 as sqlx::Type<sqlx::Postgres>>::compatible(ty)
    }
}

impl<'q> sqlx::Encode<'q, sqlx::Postgres> for DbInt {
    fn encode_by_ref(
        &self,
        buffer: &mut sqlx::postgres::PgArgumentBuffer,
    ) -> Result<sqlx::encode::IsNull, Box<dyn std::error::Error + 'static + Send + Sync>> {
        <i64 as sqlx::Encode<'q, sqlx::Postgres>>::encode_by_ref(&self.0, buffer)
    }
}

impl sqlx::Type<sqlx::Postgres> for DbTime {
    fn type_info() -> sqlx::postgres::PgTypeInfo {
        // Khai báo theo kiểu Prisma dùng thật; nhánh `TIMESTAMPTZ` vẫn được hỗ
        // trợ trong `Decode` nên đọc chéo được cả hai.
        <NaiveDateTime as sqlx::Type<sqlx::Postgres>>::type_info()
    }

    fn compatible(ty: &sqlx::postgres::PgTypeInfo) -> bool {
        <NaiveDateTime as sqlx::Type<sqlx::Postgres>>::compatible(ty)
            || <DateTime<Utc> as sqlx::Type<sqlx::Postgres>>::compatible(ty)
    }
}

impl<'q> sqlx::Encode<'q, sqlx::Postgres> for DbTime {
    fn encode_by_ref(
        &self,
        buffer: &mut sqlx::postgres::PgArgumentBuffer,
    ) -> Result<sqlx::encode::IsNull, Box<dyn std::error::Error + 'static + Send + Sync>> {
        // Ghi dạng `timestamp` (không múi giờ) đúng như cột Prisma.
        <NaiveDateTime as sqlx::Encode<'q, sqlx::Postgres>>::encode_by_ref(
            &self.0.naive_utc(),
            buffer,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn db_int_reads_all_integer_widths() {
        // `prisma Int` là INT4, còn code Rust từng khai i64 (INT8) — cả hai
        // đều phải qua `compatible`.
        use sqlx::Type;
        assert!(DbInt::compatible(
            &<i16 as Type<sqlx::Postgres>>::type_info()
        ));
        assert!(DbInt::compatible(
            &<i32 as Type<sqlx::Postgres>>::type_info()
        ));
        assert!(DbInt::compatible(
            &<i64 as Type<sqlx::Postgres>>::type_info()
        ));
        assert!(!DbInt::compatible(
            &<String as Type<sqlx::Postgres>>::type_info()
        ));
        assert_eq!(i64::from(DbInt::from(42_i64)), 42);
    }

    #[test]
    fn serializes_as_iso_utc_with_millis() {
        let value = DbTime::from(
            DateTime::parse_from_rfc3339("2026-12-06T11:33:11.123Z")
                .expect("rfc3339")
                .with_timezone(&Utc),
        );
        assert_eq!(value.to_iso(), "2026-12-06T11:33:11.123Z");

        let json = serde_json::to_string(&value).expect("serialize");
        assert_eq!(json, "\"2026-12-06T11:33:11.123Z\"");
    }

    #[test]
    fn naive_timestamps_are_interpreted_as_utc() {
        // Đây chính là cột `timestamp without time zone` của Prisma.
        let naive =
            NaiveDateTime::parse_from_str("2026-12-06T11:33:11.123", "%Y-%m-%dT%H:%M:%S%.3f")
                .expect("naive");
        assert_eq!(DbTime::from(naive).to_iso(), "2026-12-06T11:33:11.123Z");
    }

    #[test]
    fn round_trips_through_json() {
        let value = DbTime::now();
        let json = serde_json::to_string(&value).expect("serialize");
        let parsed: DbTime = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(parsed.to_iso(), value.to_iso());
    }

    /// `Type::compatible` quyết định sqlx có nhận cột hay không — nhận cả
    /// `timestamp` lẫn `timestamptz` để một handler đọc được cả hai.
    #[test]
    fn compatible_with_both_timestamp_flavours() {
        use sqlx::Type;
        let naive = <NaiveDateTime as Type<sqlx::Postgres>>::type_info();
        let zoned = <DateTime<Utc> as Type<sqlx::Postgres>>::type_info();
        assert!(DbTime::compatible(&naive));
        assert!(DbTime::compatible(&zoned));
        assert!(!DbTime::compatible(
            &<String as Type<sqlx::Postgres>>::type_info()
        ));
    }
}
