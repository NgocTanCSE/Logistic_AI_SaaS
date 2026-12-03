import { SetMetadata } from '@nestjs/common';

/**
 * Đánh dấu handler KHÔNG được bọc trong transaction tenant của request.
 *
 * `TenantSchemaInterceptor` mở một transaction Postgres 30s cho toàn bộ request
 * để giữ `app.tenant_id` + `search_path` trên cùng connection. Với handler có
 * lời gọi mạng dài (upload S3, gọi dịch vụ ngoài), transaction đó giữ connection
 * pool suốt thời gian chờ: tải cao là cạn pool, và upload xong vẫn có thể fail
 * khi commit.
 *
 * Handler dùng decorator này phải tự bảo đảm phạm vi tenant:
 *   - dùng `runAsPlatform` (bypass RLS một cách tường minh), VÀ
 *   - lọc `tenantId` trong mọi `where` (vì bypass RLS nghĩa là DB không lọc hộ).
 *
 * Không dùng decorator này cho handler đọc/ghi thuần DB — mất transaction là mất
 * tính nguyên tử.
 */
export const SKIP_TENANT_TRANSACTION = 'skip_tenant_transaction';

export const SkipTenantTransaction = () => SetMetadata(SKIP_TENANT_TRANSACTION, true);
