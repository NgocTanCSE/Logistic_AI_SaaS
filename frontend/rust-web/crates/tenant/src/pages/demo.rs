//! Khoá lạc quan và bản demo.
//!
//! - **Khoá lạc quan**: mỗi dòng tồn kho có cột `version`; điều chỉnh làm tăng
//!   version, backend từ chối ghi nếu bản gửi lên đã cũ. Trang đọc đúng dữ liệu
//!   đó từ `/inventory`, không phải ghi chú suông.
//! - **Bản demo**: đổi chế độ dữ liệu mock (`data|empty|error`) và trả seed về
//!   ban đầu. Chỉ hiện nút khi đang chạy mock — bấm ở chế độ `api` sẽ không có
//!   tác dụng và gây hiểu nhầm.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::Value;

use shared::api;
use shared::auth::Portal;
use shared::mock::{self, Mode};
use ui::{EditorialPageHeader, EditorialSection, EmptyNote, StatusLabel};

#[component]
pub fn InventoryLocking() -> impl IntoView {
    let (rows, set_rows) = signal(Vec::<Value>::new());
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);

    let reload = move || {
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Tenant, "/inventory?limit=200").await {
                Ok(value) => {
                    let list = value
                        .get("data")
                        .and_then(Value::as_array)
                        .cloned()
                        .or_else(|| value.as_array().cloned())
                        .unwrap_or_default();
                    set_rows.set(list);
                    set_loading.set(false);
                }
                Err(err) => {
                    set_error.set(Some(err.message()));
                    set_loading.set(false);
                }
            }
        });
    };
    reload();
    let retry = Callback::new(move |_| reload());

    view! {
        <section class="py-2">
            <EditorialPageHeader
                eyebrow="KHO · TỒN KHO"
                title="Khoá lạc quan"
                description="Phiên bản ghi của từng dòng tồn kho — ghi lệch phiên bản sẽ bị từ chối."
            />
            <div class="mt-6">
                <EditorialSection title="Phiên bản">
                    {move || {
                        if loading.get() {
                            return view! {
                                <div class="space-y-2">
                                    {(0..4).map(|_| view! {
                                        <div class="h-8 animate-pulse rounded-sm bg-surface-alt"></div>
                                    }).collect_view()}
                                </div>
                            }.into_any();
                        }
                        if let Some(message) = error.get() {
                            return view! {
                                <div class="space-y-3">
                                    <EmptyNote><span class="text-danger">{message}</span></EmptyNote>
                                    <button
                                        type="button"
                                        class="rounded-md border border-line-strong px-2.5 py-1 text-[11px] font-medium text-ink hover:bg-surface-alt"
                                        on:click=move |_| retry.run(())
                                    >"Thử lại"</button>
                                </div>
                            }.into_any();
                        }
                        let list = rows.get();
                        if list.is_empty() {
                            return view! { <EmptyNote>"Chưa có dòng tồn kho."</EmptyNote> }.into_any();
                        }
                        view! {
                            <table class="w-full border-collapse text-[12px]">
                                <thead class="border-b border-line-strong">
                                    <tr>
                                        <th class="px-3 py-2 text-left text-[10px] font-semibold uppercase tracking-[0.14em] text-ink-faint first:pl-0">"Mã hàng"</th>
                                        <th class="px-3 py-2 text-left text-[10px] font-semibold uppercase tracking-[0.14em] text-ink-faint">"Kho"</th>
                                        <th class="px-3 py-2 text-left text-[10px] font-semibold uppercase tracking-[0.14em] text-ink-faint">"Lô"</th>
                                        <th class="px-3 py-2 text-left text-[10px] font-semibold uppercase tracking-[0.14em] text-ink-faint">"Phiên bản"</th>
                                        <th class="px-3 py-2 text-left text-[10px] font-semibold uppercase tracking-[0.14em] text-ink-faint">"Cập nhật"</th>
                                    </tr>
                                </thead>
                                <tbody class="divide-y divide-line">
                                    {list.into_iter().map(|row| {
                                        let sku = field(&row, "productSku");
                                        let warehouse = field(&row, "warehouseId");
                                        let batch = field(&row, "batchNumber");
                                        let version = row.get("version").and_then(Value::as_i64).unwrap_or(0);
                                        let updated = row.get("updatedAt").and_then(Value::as_str).unwrap_or_default();
                                        view! {
                                            <tr class="h-9">
                                                <td class="px-3 font-mono text-[11px] text-ink first:pl-0">{sku}</td>
                                                <td class="px-3 text-ink-soft">{warehouse}</td>
                                                <td class="px-3 font-mono text-[11px] text-ink-soft">{batch}</td>
                                                <td class="px-3 tabular-nums text-ink">{format!("v{version}")}</td>
                                                <td class="px-3 tabular-nums text-[10px] text-ink-faint">
                                                    {shared::format::format_datetime(updated)}
                                                </td>
                                            </tr>
                                        }
                                    }).collect_view()}
                                </tbody>
                            </table>
                        }.into_any()
                    }}
                </EditorialSection>
            </div>
            <p class="mt-4 max-w-[62ch] text-[11px] leading-5 text-ink-faint">
                "Phiên bản tăng mỗi lần điều chỉnh, nhận hàng hoặc chuyển kho. Gửi kèm phiên bản cũ sẽ bị từ chối "
                "để hai người cùng sửa một dòng không ghi đè nhau."
            </p>
        </section>
    }
}

fn field(row: &Value, key: &str) -> String {
    row.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

#[component]
pub fn Demo() -> impl IntoView {
    let (mode, set_mode) = signal(Mode::read());
    let (notice, set_notice) = signal(None::<String>);

    let apply = move |next: Mode| {
        next.write();
        set_mode.set(next);
        set_notice.set(Some(format!(
            "Đã đặt chế độ {}.",
            match next {
                Mode::Data => "dữ liệu",
                Mode::Empty => "rỗng",
                Mode::Error => "lỗi",
            }
        )));
    };

    let reset = move |_| {
        mock::reset(Portal::Tenant);
        set_mode.set(Mode::Data);
        set_notice.set(Some(
            "Đã trả dữ liệu mock về ban đầu. Tải lại trang để thấy seed.".to_string(),
        ));
    };

    view! {
        <section class="py-2">
            <EditorialPageHeader
                eyebrow="HỆ THỐNG"
                title="Bản demo"
                description="Đổi trạng thái dữ liệu để kiểm tra giao diện, hoặc trả dữ liệu mẫu về ban đầu."
            />
            <div class="mt-6 max-w-2xl space-y-5">
                <EditorialSection title="Chế độ dữ liệu">
                    <div class="flex flex-wrap items-center gap-2">
                        <button
                            type="button"
                            class="h-9 rounded-md border border-line-strong px-3 text-[12px] font-medium text-ink hover:bg-surface-alt"
                            on:click=move |_| apply(Mode::Data)
                        >"Dữ liệu"</button>
                        <button
                            type="button"
                            class="h-9 rounded-md border border-line-strong px-3 text-[12px] font-medium text-ink hover:bg-surface-alt"
                            on:click=move |_| apply(Mode::Empty)
                        >"Rỗng"</button>
                        <button
                            type="button"
                            class="h-9 rounded-md border border-line-strong px-3 text-[12px] font-medium text-ink hover:bg-surface-alt"
                            on:click=move |_| apply(Mode::Error)
                        >"Lỗi"</button>
                        <span class="ml-2 text-[11px] text-ink-soft">
                            "Đang dùng: "
                            <StatusLabel tone=match mode.get() {
                                Mode::Data => ui::StatusTone::Success,
                                Mode::Empty => ui::StatusTone::Warning,
                                Mode::Error => ui::StatusTone::Danger,
                            }>
                                {match mode.get() {
                                    Mode::Data => "Dữ liệu",
                                    Mode::Empty => "Rỗng",
                                    Mode::Error => "Lỗi",
                                }}
                            </StatusLabel>
                        </span>
                    </div>
                    <p class="mt-3 text-[11px] leading-5 text-ink-soft">
                        "Chế độ lưu trong "
                        <code class="rounded-sm bg-surface-alt px-1 py-0.5 font-mono text-[11px] text-ink">
                            "smartlogi_mock_mode"
                        </code>
                        ". Đổi chế độ ảnh hưởng mọi trang trong portal này."
                    </p>
                </EditorialSection>

                <EditorialSection title="Dữ liệu mẫu">
                    <p class="mb-3 text-[11px] leading-5 text-ink-soft">
                        "Thao tác ghi trong lúc thử được lưu vào trình duyệt. Trả seed sẽ xoá các thay đổi đó."
                    </p>
                    <button
                        type="button"
                        class="h-9 rounded-md bg-danger px-3 text-[12px] font-medium text-surface transition-colors hover:bg-danger/90"
                        on:click=reset
                    >"Trả dữ liệu về ban đầu"</button>
                </EditorialSection>

                {move || notice.get().map(|message| view! {
                    <p class="border-l-2 border-accent py-1 pl-3 text-[11px] text-ink">{message}</p>
                })}
            </div>
        </section>
    }
}
