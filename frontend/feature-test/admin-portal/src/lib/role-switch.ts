/**
 * Công cụ XEM TRƯỚC giao diện của admin portal — KHÔNG phải phân quyền.
 *
 * `switchRole()` chỉ đổi vai trò đang hiển thị trong localStorage và ghi cờ
 * `smartlogi_admin_role_preview` để các thành phần UI biết đang ở chế độ xem
 * trước. Token không bao giờ bị sửa: chữ ký JWT do backend cấp, mọi thay đổi
 * client-side sẽ tạo ra token không hợp lệ.
 *
 * Quyền thật do backend quyết định (JWT + guard trong core-api). Giao diện chỉ
 * ẩn/hiện thành phần theo vai trò xem trước, không cấp thêm quyền.
 *
 * Lưu ý: giá trị `user.role` ghi ở đây là trạng thái xem trước cục bộ. Khi gọi
 * máy chủ, đừng gửi kèm vai trò này dưới danh nghĩa quyền hạn; máy chủ luôn đọc
 * vai trò từ token đã ký.
 */
const USER_KEY = 'smartlogi_admin_user';
const TOKEN_KEY = 'smartlogi_admin_token';
const PREVIEW_KEY = 'smartlogi_admin_role_preview';

/**
 * Đọc payload JWT (chỉ đọc, không xác thực chữ ký, không ghi lại token).
 * Dùng để khôi phục vai trò thật khi thoát chế độ xem trước.
 */
function readTokenRole(token: string | null): string | null {
  if (!token) return null;
  try {
    const payload = token.split('.')[1];
    if (!payload) return null;
    // JWT dùng base64url và có thể thiếu padding: chuẩn hoá trước khi atob.
    const normalized = payload.replace(/-/g, '+').replace(/_/g, '/');
    const padded = normalized.padEnd(normalized.length + ((4 - (normalized.length % 4)) % 4), '=');
    const decoded = atob(padded);
    const parsed = JSON.parse(decoded) as Record<string, unknown>;
    const role = parsed?.role;
    return typeof role === 'string' && role ? role : null;
  } catch {
    return null;
  }
}

/**
 * Đổi vai trò HIỂN THỊ (chế độ xem trước giao diện).
 *
 * - Ghi cờ `smartlogi_admin_role_preview`.
 * - Cập nhật `user.role` trong localStorage để UI phản ánh ngay.
 * - Không sửa token, không gọi mạng.
 *
 * Trả về `true` nếu đã ghi được cờ xem trước.
 */
export async function switchRole(newRole: string): Promise<boolean> {
  if (typeof window === 'undefined') return false;

  const userRaw = window.localStorage.getItem(USER_KEY);
  if (!userRaw) return false;

  try {
    const user = JSON.parse(userRaw);
    user.role = newRole;
    window.localStorage.setItem(USER_KEY, JSON.stringify(user));
    window.localStorage.setItem(PREVIEW_KEY, newRole);

    // Dispatch a storage event so other tabs/components can react.
    window.dispatchEvent(new StorageEvent('storage', {
      key: USER_KEY,
      newValue: JSON.stringify(user),
    }));

    return true;
  } catch {
    return false;
  }
}

/** Có đang ở chế độ xem trước giao diện hay không. */
export function isRolePreview(): boolean {
  if (typeof window === 'undefined') return false;
  return window.localStorage.getItem(PREVIEW_KEY) !== null;
}

/**
 * Thoát chế độ xem trước: xoá cờ và khôi phục `user.role` từ payload token
 * thật (chỉ đọc). Token giữ nguyên, không ghi lại.
 */
export function clearRolePreview(): boolean {
  if (typeof window === 'undefined') return false;

  try {
    const wasPreview = window.localStorage.getItem(PREVIEW_KEY) !== null;
    window.localStorage.removeItem(PREVIEW_KEY);

    const tokenRole = readTokenRole(window.localStorage.getItem(TOKEN_KEY));
    const userRaw = window.localStorage.getItem(USER_KEY);
    if (userRaw) {
      const user = JSON.parse(userRaw);
      if (tokenRole) {
        user.role = tokenRole;
      }
      window.localStorage.setItem(USER_KEY, JSON.stringify(user));
      window.dispatchEvent(new StorageEvent('storage', {
        key: USER_KEY,
        newValue: JSON.stringify(user),
      }));
    }

    return wasPreview || tokenRole !== null;
  } catch {
    return false;
  }
}

/**
 * Vai trò đang hiển thị (có thể là vai trò xem trước, client-only).
 */
export function getCurrentRole(): string | null {
  if (typeof window === 'undefined') return null;
  const userRaw = window.localStorage.getItem(USER_KEY);
  if (!userRaw) return null;
  try {
    const user = JSON.parse(userRaw);
    return user.role || null;
  } catch {
    return null;
  }
}

/**
 * Vai trò thật trong phiên đăng nhập, đọc từ payload token (chỉ đọc).
 * Không phụ thuộc vào `user.role` trong localStorage vì giá trị đó có thể đang
 * bị đổi bởi chế độ xem trước.
 */
export function getSessionRole(): string | null {
  if (typeof window === 'undefined') return null;
  return readTokenRole(window.localStorage.getItem(TOKEN_KEY));
}
