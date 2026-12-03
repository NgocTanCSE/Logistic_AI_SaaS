'use client';

import { useState, useEffect } from 'react';
import { Button, Input } from 'ui-components';
import { EditorialPageHeader, EditorialSection, StatusLabel } from 'ui-kit';
import { useAuth } from '@/lib/auth-context';
import { switchRole, clearRolePreview, isRolePreview, getSessionRole } from '@/lib/role-switch';
import { ROLES } from '@/lib/roles';
import { initStore, getOne, update, UserProfile } from '@/lib/local-store';

export default function AdminProfile() {
  const { user, logout } = useAuth();
  const [profile, setProfile] = useState<any>(null);
  const [fullName, setFullName] = useState('');
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);
  const [saveMsg, setSaveMsg] = useState<string | null>(null);
  const [saveMsgType, setSaveMsgType] = useState<'success' | 'danger'>('success');
  const [oldPassword, setOldPassword] = useState('');
  const [newPassword, setNewPassword] = useState('');
  const [confirmNewPassword, setConfirmNewPassword] = useState('');
  const [changingPassword, setChangingPassword] = useState(false);
  const [passwordMsg, setPasswordMsg] = useState<string | null>(null);
  const [roleSwitching, setRoleSwitching] = useState(false);
  const [roleMsg, setRoleMsg] = useState<string | null>(null);
  const [previewing, setPreviewing] = useState(false);

  useEffect(() => {
    setPreviewing(isRolePreview());
    loadProfile();
  }, []);

  const loadProfile = async () => {
    setLoading(true);
    try {
      initStore();
      const cached = getOne('adminProfile', 'current');
      const data: UserProfile = cached || { id: 'current', email: user?.email, role: user?.role, fullName: user?.name };
      // Ghi đè vai trò hiển thị bằng vai trò trong phiên đăng nhập (đọc từ token,
      // không phải vai trò xem trước) để nhãn "Role trong phiên đăng nhập" luôn đúng.
      setProfile({ ...data, role: getSessionRole() ?? data.role });
      setFullName(data.fullName || user?.email?.split('@')[0] || '');
    } catch {
      setProfile(null);
    } finally {
      setLoading(false);
    }
  };

  const handleSaveProfile = async (e: React.FormEvent) => {
    e.preventDefault();
    setSaving(true);
    setSaveMsg(null);
    try {
      const record = update('adminProfile', 'current', { fullName }) as UserProfile | null;
      if (record) {
        // Giữ vai trò phiên đăng nhập, không lấy vai trò xem trước từ store.
        setProfile({ ...record, role: getSessionRole() ?? record.role });
        setSaveMsg('Đã lưu họ tên.');
        setSaveMsgType('success');
      }
    } catch (err: any) {
      setProfile({ ...profile, fullName });
      setSaveMsg('Đã lưu họ tên trên thiết bị này. Máy chủ chưa phản hồi.');
      setSaveMsgType('danger');
    } finally {
      setSaving(false);
    }
  };

  const handleChangePassword = async (e: React.FormEvent) => {
    e.preventDefault();
    setPasswordMsg(null);

    if (newPassword !== confirmNewPassword) {
      setPasswordMsg('Passwords do not match.');
      return;
    }
    if (newPassword.length < 8) {
      setPasswordMsg('Password must be at least 8 characters.');
      return;
    }

    setChangingPassword(true);
    try {
      const res = await authApiPost('/admin/auth/change-password', { oldPassword, newPassword });
      if (res?.ok) {
        setPasswordMsg('Password changed successfully.');
        setOldPassword('');
        setNewPassword('');
        setConfirmNewPassword('');
      } else {
        setPasswordMsg(res?.message || 'Failed to change password.');
      }
    } catch {
      setPasswordMsg('Failed to change password. Your password may not match.');
    } finally {
      setChangingPassword(false);
    }
  };

  const handleSwitchRole = async (newRole: string) => {
    setRoleSwitching(true);
    setRoleMsg(null);
    try {
      const ok = await switchRole(newRole);
      if (ok) {
        const currentRole = ROLES[newRole] || newRole.replace(/_/g, ' ');
        setPreviewing(true);
        setRoleMsg(`Đang xem trước giao diện với vai trò ${currentRole}. Quyền thật do máy chủ quyết định. Trang sẽ tải lại để áp dụng giao diện.`);
        setTimeout(() => window.location.reload(), 1500);
      } else {
        setRoleMsg('Không đổi được vai trò xem trước.');
      }
    } catch {
      setRoleMsg('Không đổi được vai trò xem trước.');
    } finally {
      setRoleSwitching(false);
    }
  };

  const handleClearPreview = () => {
    const ok = clearRolePreview();
    // Đọc lại cờ thật thay vì đoán, phòng trường hợp localStorage bị chặn.
    setPreviewing(isRolePreview());
    setRoleMsg(
      ok
        ? 'Đã thoát chế độ xem trước. Vai trò hiển thị đã trở về vai trò trong phiên đăng nhập. Trang sẽ tải lại.'
        : 'Không có chế độ xem trước nào đang bật.',
    );
    if (ok) setTimeout(() => window.location.reload(), 1200);
  };

  const displayRole = user?.role || profile?.role || 'SUPER_ADMIN';

  return (
    <div>
      <EditorialPageHeader
        eyebrow="Administration"
        title="Profile"
        description="Manage your account information, password, and role permissions."
        meta={
          <div className="text-[11px] leading-5">
            <StatusLabel tone={user?.role === 'SUPER_ADMIN' ? 'success' : 'info'}>
              {roleOf(displayRole)} · {displayRole}
            </StatusLabel>
          </div>
        }
      />

      {/* Role-preview quick bar — chỉ đổi giao diện, không đổi quyền */}
      <EditorialSection eyebrow="Access" title="Xem trước giao diện theo vai trò">
        <p className="mb-3 max-w-2xl text-[12px] leading-5 text-ink-soft">
          Chế độ xem trước giao diện — không thay đổi quyền thật. Các nút dưới đây chỉ đổi vai trò
          hiển thị để kiểm tra bố cục; quyền truy cập thật vẫn do máy chủ quyết định theo token đăng nhập.
        </p>
        <div className="mb-3 flex flex-wrap items-center justify-between gap-3 rounded-md border-l-2 border-warning bg-surface px-3 py-2 text-[12px] text-ink-soft">
          <StatusLabel tone={previewing ? 'warning' : 'neutral'}>
            {previewing
              ? 'Đang bật chế độ xem trước giao diện. Vai trò hiển thị không phải quyền thật.'
              : 'Chế độ xem trước đang tắt. Vai trò hiển thị là vai trò trong phiên đăng nhập.'}
          </StatusLabel>
          <Button variant="outline" size="sm" onClick={handleClearPreview} disabled={!previewing}>
            Thoát xem trước
          </Button>
        </div>
        <div className="flex flex-wrap gap-2">
          {Object.entries(ROLES).map(([value, label]) => (
            <Button
              key={value}
              variant={value === displayRole ? 'primary' : 'outline'}
              size="sm"
              onClick={() => handleSwitchRole(value)}
              disabled={roleSwitching || value === displayRole}
            >
              {value === displayRole ? `Đang xem: ${label}` : `Xem với ${label}`}
            </Button>
          ))}
        </div>
        {roleMsg && (
          <p className="mt-3 text-[12px] text-ink-soft">{roleMsg}</p>
        )}
      </EditorialSection>

      <div className="grid gap-6 lg:grid-cols-3">
        {/* Profile card */}
        <EditorialSection eyebrow="Account" title="Personal info" className="lg:col-span-2">
          {loading ? (
            <p className="text-[12px] text-ink-faint">Loading profile…</p>
          ) : profile ? (
            <form onSubmit={handleSaveProfile} className="max-w-lg space-y-5">
              <div className="space-y-3 border-b border-line pb-5">
                <div>
                  <label htmlFor="profile-email" className="text-[11px] font-medium text-ink-soft">Email</label>
                  <p className="mt-1 h-9 rounded-md border border-line bg-surface-alt px-3 text-[13px] text-ink">
                    {profile.email || '—'}
                  </p>
                </div>
                <div>
                  <label htmlFor="profile-role" className="text-[11px] font-medium text-ink-soft">Role trong phiên đăng nhập</label>
                  <p className="mt-1 h-9 rounded-md border border-line bg-surface-alt px-3 text-[13px] text-ink">
                    {String(profile.role || 'SUPER_ADMIN').replace(/_/g, ' ')}
                  </p>
                </div>
              </div>

              <div>
                <Input
                  id="profile-full-name"
                  label="Full name"
                  value={fullName}
                  onChange={(e) => setFullName(e.target.value)}
                  placeholder="Your full name"
                  required
                />
              </div>

              {saveMsg && (
                <p className={`text-[12px] ${saveMsgType === 'success' ? 'text-success' : 'text-danger'}`}>
                  {saveMsg}
                </p>
              )}

              <Button type="submit" variant="primary" disabled={saving} isLoading={saving}>
                {saving ? 'Saving…' : 'Save changes'}
              </Button>
            </form>
          ) : (
            <div className="flex flex-col items-center gap-2 rounded-lg border border-line bg-surface-alt p-10 text-center">
              <p className="text-[12px] text-danger">Failed to load profile.</p>
              <Button variant="outline" size="sm" onClick={loadProfile}>
                Try again
              </Button>
            </div>
          )}
        </EditorialSection>

        {/* Security card */}
        <EditorialSection eyebrow="Access & security" title="Password">
          <form onSubmit={handleChangePassword} className="max-w-sm space-y-4">
            <div>
              <Input label="Current password" type="password" value={oldPassword} onChange={(e) => setOldPassword(e.target.value)} placeholder="Enter current password" required />
            </div>
            <div>
              <Input label="New password" type="password" value={newPassword} onChange={(e) => setNewPassword(e.target.value)} placeholder="Min. 8 characters" required minLength={8} />
            </div>
            <div>
              <Input label="Confirm new password" type="password" value={confirmNewPassword} onChange={(e) => setConfirmNewPassword(e.target.value)} placeholder="Re-enter new password" required minLength={8} />
            </div>
            {passwordMsg && (
              <p className={`text-[12px] ${passwordMsg.includes('successfully') ? 'text-success' : 'text-danger'}`}>
                {passwordMsg}
              </p>
            )}
            <Button type="submit" variant="secondary" disabled={changingPassword} isLoading={changingPassword}>
              {changingPassword ? 'Updating…' : 'Update password'}
            </Button>
          </form>
        </EditorialSection>
      </div>

      <EditorialSection eyebrow="Session" title="Sign out">
        <p className="mb-4 text-[12px] text-ink-soft">Sign out of your current session on this device.</p>
        <div className="flex gap-2">
          <Button variant="danger" size="sm" onClick={logout}>
            Sign out
          </Button>
        </div>
      </EditorialSection>
    </div>
  );
}

function roleOf(role?: string) {
  if (!role) return 'Admin';
  return role.replace(/_/g, ' ').toLowerCase().replace(/\b\w/g, (c) => c.toUpperCase());
}

/**
 * Core helper — route auth calls through a single point so the data layer
 * stays on local-store only.
 */
async function authApiPost(path: string, payload: unknown) {
  try {
    const res = await fetch(path, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(payload),
    });
    const body = await res.json();
    return { ok: res.ok, message: body?.message };
  } catch {
    return { ok: false, message: 'Failed to change password. Please try again.' };
  }
}
