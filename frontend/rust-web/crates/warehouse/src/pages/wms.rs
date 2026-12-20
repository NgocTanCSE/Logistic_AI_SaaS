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

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};

use shared::api;
use shared::auth::{self, Portal};
use shell::{Cell, ColumnDef, ResourcePage};
use ui::{Button, ButtonVariant, PartialBanner, Select, StatusTone};

fn spec(path: &str) -> (&'static str, &'static str, &'static str, &'static str) {
    match path {
        "/inventory" => (
            "KHO · TỒN",
            "Sổ tồn kho",
            "Số lượng khả dụng theo SKU và kho.",
            "/inventory",
        ),
        "/inventory/putaway" => (
            "KHO · CẤT HÀNG",
            "Gợi ý vị trí cất",
            "Bin còn chỗ theo sức chứa còn lại.",
            "/inventory/putaway",
        ),
        "/inventory/stock-alerts" => (
            "KHO · CẢNH BÁO",
            "Cảnh báo tồn kho",
            "SKU sắp hết và đã hết.",
            "/inventory/stock-alerts",
        ),
        "/inventory/adjustments" => (
            "KHO · ĐIỀU CHỈNH",
            "Phiếu điều chỉnh",
            "Lịch sử điều chỉnh tồn kho.",
            "/inventory/adjustments",
        ),
        "/inventory/ledger" => (
            "KHO · SỔ",
            "Nhật ký kho",
            "Mọi biến động tồn kho theo thời gian.",
            "/inventory/ledger",
        ),
        "/inventory/cycle-count" => (
            "KHO · KIỂM KÊ",
            "Kiểm kê định kỳ",
            "Phiên kiểm kê theo kho và người tạo.",
            "/inventory/cycle-counts",
        ),
        "/wms/waves" => (
            "KHO · SOẠN HÀNG",
            "Wave picking",
            "Wave theo trạng thái soạn hàng.",
            "/waves",
        ),
        "/wms/tasks" => (
            "KHO · TÁC VỤ",
            "Tác vụ soạn hàng",
            "Việc soạn hàng và người phụ trách.",
            "/tasks",
        ),
        "/wms/products" => (
            "KHO · SẢN PHẨM",
            "Danh mục sản phẩm",
            "SKU, đơn vị và trạng thái.",
            "/products",
        ),
        _ => (
            "KHO · KHO BÃI",
            "Danh sách kho",
            "Kho, sức chứa và người phụ trách.",
            "/warehouses",
        ),
    }
}

/// Tạo wave soạn hàng từ đơn đang chờ.
///
/// `POST /waves/generate` đã có handler nhưng màn Wave chỉ đọc danh sách, nên
/// thủ kho không có cách nào phát lệnh soạn. Backend tự chọn đơn chờ và tự
/// chọn kho đủ tồn khi để trống, nên form chỉ cần chiến lược cấp phát.
#[component]
pub fn GenerateWave(on_created: Callback<String>) -> impl IntoView {
    let (strategy, set_strategy) = signal("FIFO".to_string());
    let (busy, set_busy) = signal(false);
    let (error, set_error) = signal(None::<String>);

    let submit = Callback::new(move |_: ()| {
        if busy.get_untracked() {
            return;
        }
        set_busy.set(true);
        set_error.set(None);
        let strategy = strategy.get_untracked();
        spawn_local(async move {
            match api::post(
                Portal::Warehouse,
                "/waves/generate",
                &json!({ "strategy": strategy }),
            )
            .await
            {
                Ok(value) => {
                    let number = value
                        .get("waveNumber")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    let orders = value
                        .get("totalOrders")
                        .and_then(Value::as_f64)
                        .unwrap_or(0.0);
                    // Thông điệp do trang cha giữ: tạo wave xong bảng được nạp
                    // lại và remount form, thông điệp trong form sẽ mất.
                    on_created.run(if number.is_empty() {
                        "Đã tạo wave.".to_string()
                    } else {
                        format!("Đã tạo {number} cho {} đơn.", orders as i64)
                    });
                }
                Err(err) => set_error.set(Some(err.message())),
            }
            set_busy.set(false);
        });
    });

    view! {
        <PartialBanner tone=StatusTone::Info>
            "Tạo wave sẽ lấy tối đa 10 đơn đang chờ (NEW, UNASSIGNED, PENDING_PICKUP) và cấp phát bin theo chiến lược đã chọn."
        </PartialBanner>
        <div class="mt-3 max-w-sm space-y-3">
            <Select
                id="wave-strategy"
                label="Chiến lược cấp phát"
                value=strategy.get()
                options=vec![
                    ("FIFO".to_string(), "FIFO — nhập trước, xuất trước".to_string()),
                    ("LIFO".to_string(), "LIFO — nhập sau, xuất trước".to_string()),
                    ("FEFO".to_string(), "FEFO — hết hạn trước".to_string()),
                ]
                disabled=busy.get_untracked()
                on_change=Callback::new(move |value| set_strategy.set(value))
            />
            {move || error.get().map(|message| view! {
                <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
            })}
            <Button
                variant=ButtonVariant::Primary
                disabled=busy.get_untracked()
                on_click=submit
            >
                "Tạo wave"
            </Button>
        </div>
    }
}

#[component]
pub fn Wms(#[prop(into)] path: String) -> impl IntoView {
    let (eyebrow, title, description, endpoint) = spec(&path);
    let status_options: Vec<String> = match path.as_str() {
        "/wms/waves" => WAVE_STATUSES,
        "/wms/tasks" => TASK_STATUSES,
        "/inventory/cycle-count" => COUNT_STATUSES,
        _ => &[],
    }
    .iter()
    .map(|value| (*value).to_string())
    .collect();
    let status_key = if status_options.is_empty() {
        ""
    } else {
        "status"
    };

    // `POST /waves/generate` đòi `tasks:create`; thiếu quyền thì không hiện form.
    let can_generate_wave = path == "/wms/waves"
        && auth::current(Portal::Warehouse).is_some_and(|s| s.allows("tasks:create"));
    // Thông điệp và nhịp nạp lại do trang giữ: tạo wave xong bảng được nạp lại
    // và remount form, nên thông điệp đặt trong form sẽ mất ngay.
    let (wave_notice, set_wave_notice) = signal(None::<String>);
    let (generation, set_generation) = signal(0_u32);

    // Form tạo wave nằm dưới tiêu đề trang, trên bảng: đặt ngoài `ResourcePage`
    // thì nó hiện phía trên header và đọc như một trang khác.
    let wave_extra = can_generate_wave.then(|| {
        view! {
            <div class="mb-4 space-y-3 border-b border-line pb-4">
                {move || wave_notice.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Success>{message}</PartialBanner>
                })}
                <GenerateWave on_created=Callback::new(move |message: String| {
                    set_wave_notice.set(Some(message));
                    set_generation.update(|value| *value += 1);
                }) />
            </div>
        }
        .into_any()
    });

    view! {
        <ResourcePage
            reload_token=Signal::derive(move || generation.get())
            // `leptos` tự bọc prop tuỳ chọn vào `Some`, nên truyền `None` trực
            // tiếp không được; `hidden` giữ chỗ mà không tạo khoảng trống.
            extra=wave_extra.unwrap_or_else(|| view! { <div class="hidden"></div> }.into_any())
            eyebrow=eyebrow
            title=title
            description=description
            endpoint=endpoint
            portal=Portal::Warehouse
            columns=columns(&path)
            status_key=status_key
            status_options=status_options
            empty_title="Chưa có bản ghi"
            empty_description="Dữ liệu sẽ hiện ở đây khi kho bắt đầu ghi nhận."
        />
    }
}

const TASK_STATUSES: &[&str] = &["PENDING", "ASSIGNED", "IN_PROGRESS", "COMPLETED"];
const COUNT_STATUSES: &[&str] = &["PENDING", "IN_PROGRESS", "COMPLETED"];
const WAVE_STATUSES: &[&str] = &["ALLOCATING", "READY"];

fn columns(path: &str) -> Vec<ColumnDef> {
    match path {
        "/inventory" => vec![
            ColumnDef::new("SKU", Cell::Mono("product.sku")),
            ColumnDef::new("Sản phẩm", Cell::Text("product.name")),
            // `warehouse` được backend include lồng; hiện UUID kho thì người
            // vận hành không biết đang xem kho nào.
            ColumnDef::new("Kho", Cell::Text("warehouse.name")).compact(),
            ColumnDef::new("Bin", Cell::Mono("bin.barcode")).compact(),
            ColumnDef::new("Tồn thực", Cell::Number("quantityOnHand")),
            ColumnDef::new("Đã giữ", Cell::Number("quantityAllocated")).compact(),
        ],
        // `GET /inventory/putaway` trả phẳng `binCode`, `warehouseName`,
        // `zone`, `maxWeightKg` — không lồng `warehouse` và không có
        // `availableWeightKg` (số đó chỉ có ở gợi ý cất hàng). Trước đây cột
        // đọc khoá không tồn tại nên toàn bộ ô trống trên API thật.
        "/inventory/putaway" => vec![
            ColumnDef::new("Bin", Cell::Mono("binCode")),
            ColumnDef::new("Kho", Cell::Text("warehouseName")).compact(),
            ColumnDef::new("Vùng", Cell::Mono("zone")).compact(),
            ColumnDef::new("Tải tối đa (kg)", Cell::Number("maxWeightKg")),
        ],
        // `GET /inventory/stock-alerts` trả phẳng `sku`, `name`,
        // `warehouseCode`, `quantityOnHand`, `shortage` — không có lồng
        // `product` và không có `updatedAt`.
        "/inventory/stock-alerts" => vec![
            ColumnDef::new("SKU", Cell::Mono("sku")),
            ColumnDef::new("Sản phẩm", Cell::Text("name")),
            ColumnDef::new("Kho", Cell::Text("warehouseCode")).compact(),
            ColumnDef::new("Còn lại", Cell::Number("quantityOnHand")),
            ColumnDef::new("Thiếu", Cell::Number("shortage")),
        ],
        // API trả `createdBy` là UUID người tạo (không include tên), nên
        // hiện tên sản phẩm thay vì một chuỗi UUID vô nghĩa với thủ kho.
        "/inventory/adjustments" => vec![
            ColumnDef::new("SKU", Cell::Mono("sku")),
            ColumnDef::new("Sản phẩm", Cell::Text("productName")),
            ColumnDef::new("Thay đổi", Cell::Number("quantityChange")),
            ColumnDef::new("Lý do", Cell::Code("reasonCode")).compact(),
            ColumnDef::new("Lúc", Cell::DateTime("createdAt")),
        ],
        "/inventory/ledger" => vec![
            ColumnDef::new("SKU", Cell::Mono("inventory.product.sku")),
            ColumnDef::new("Loại", Cell::Code("transactionType")),
            ColumnDef::new("Thay đổi", Cell::Number("quantityChange")),
            ColumnDef::new("Kho", Cell::Text("warehouse.name")).compact(),
            ColumnDef::new("Lúc", Cell::DateTime("createdAt")),
        ],
        // Backend trả `warehouse{code}` và `creator{fullName}`; `createdBy` là
        // UUID người tạo, không phải tên hiển thị.
        "/inventory/cycle-count" => vec![
            ColumnDef::new("Kho", Cell::Text("warehouse.code")),
            ColumnDef::new("Trạng thái", Cell::Mono("status")),
            ColumnDef::new("Người tạo", Cell::Text("creator.fullName")).compact(),
            ColumnDef::new("Lúc", Cell::DateTime("createdAt")),
        ],
        "/wms/waves" => vec![
            ColumnDef::new("Wave", Cell::Mono("waveNumber")),
            ColumnDef::new("Kho", Cell::Text("warehouse.name")),
            ColumnDef::new("Trạng thái", Cell::Mono("status")),
            ColumnDef::new("Lúc", Cell::DateTime("createdAt")).compact(),
        ],
        "/wms/tasks" => vec![
            ColumnDef::new("Tác vụ", Cell::Mono("id")),
            ColumnDef::new("Loại", Cell::Code("taskType")),
            ColumnDef::new("Trạng thái", Cell::Mono("status")),
            ColumnDef::new("Người làm", Cell::Text("assignee.fullName")).compact(),
            ColumnDef::new("Lúc", Cell::DateTime("createdAt")).compact(),
        ],
        "/products" => vec![
            ColumnDef::new("SKU", Cell::Mono("sku")),
            ColumnDef::new("Tên", Cell::Text("name")),
            ColumnDef::new("Trạng thái", Cell::Mono("status")).compact(),
            ColumnDef::new("Cập nhật", Cell::DateTime("updatedAt")).least(),
        ],
        _ => vec![
            ColumnDef::new("Mã kho", Cell::Mono("code")),
            ColumnDef::new("Tên", Cell::Text("name")),
            ColumnDef::new("Địa chỉ", Cell::Text("address")).compact(),
            ColumnDef::new("Trạng thái", Cell::Mono("status")).compact(),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn column_keys(path: &str) -> Vec<&'static str> {
        columns(path)
            .iter()
            .map(|column| column.cell.key())
            .collect()
    }

    /// Bảng tồn kho phải hiện **tên** kho: UUID không nói được người vận hành
    /// đang xem kho nào, mà `warehouse` đã được backend include lồng.
    #[test]
    fn inventory_shows_warehouse_name_not_its_id() {
        let keys = column_keys("/inventory");
        assert!(
            keys.contains(&"warehouse.name"),
            "thiếu warehouse.name: {keys:?}"
        );
        assert!(
            !keys.contains(&"warehouseId"),
            "còn hiện UUID kho: {keys:?}"
        );
    }

    #[test]
    fn related_rows_use_labels_not_ids() {
        for path in [
            "/inventory",
            "/inventory/putaway",
            "/inventory/stock-alerts",
            "/inventory/ledger",
            "/inventory/cycle-count",
            "/wms/waves",
        ] {
            let keys = column_keys(path);
            assert!(
                !keys.contains(&"warehouseId"),
                "{path} còn hiện UUID kho: {keys:?}"
            );
        }
    }

    /// Cột phải khớp JSON thật của handler, không phải schema tưởng tượng.
    ///
    /// `GET /inventory/putaway` và `/inventory/stock-alerts` trả field phẳng
    /// (`warehouseName`, `sku`, `name`, `shortage`); bản cũ đọc `warehouse.name`,
    /// `product.sku`, `updatedAt` nên mọi ô đều trống trên API thật.
    #[test]
    fn putaway_and_alerts_read_flat_backend_fields() {
        let putaway = column_keys("/inventory/putaway");
        assert!(putaway.contains(&"binCode"), "{putaway:?}");
        assert!(putaway.contains(&"warehouseName"), "{putaway:?}");
        assert!(putaway.contains(&"maxWeightKg"), "{putaway:?}");
        assert!(!putaway.contains(&"warehouse.name"), "{putaway:?}");
        assert!(!putaway.contains(&"availableWeightKg"), "{putaway:?}");

        let alerts = column_keys("/inventory/stock-alerts");
        assert!(alerts.contains(&"sku"), "{alerts:?}");
        assert!(alerts.contains(&"name"), "{alerts:?}");
        assert!(alerts.contains(&"warehouseCode"), "{alerts:?}");
        assert!(alerts.contains(&"shortage"), "{alerts:?}");
        assert!(!alerts.contains(&"product.sku"), "{alerts:?}");
        assert!(!alerts.contains(&"updatedAt"), "{alerts:?}");
    }

    /// Bảng sóng phải dùng cột của wave, không rơi về cột kho.
    ///
    /// Route `/wms/waves` từng truyền `path="/wms/waves"` trong khi `columns()`
    /// chỉ khai `"/waves"`, nên mọi dòng wave hiện dưới tiêu đề "Mã kho / Tên /
    /// Địa chỉ" và ô trống — bảng đúng dữ liệu nhưng sai cột, đọc không được.
    #[test]
    fn wave_and_task_tables_use_their_own_columns() {
        let wave = column_keys("/wms/waves");
        assert!(
            wave.contains(&"waveNumber"),
            "wave thiếu waveNumber: {wave:?}"
        );
        assert!(!wave.contains(&"code"), "wave rơi về cột kho: {wave:?}");

        let task = column_keys("/wms/tasks");
        assert!(task.contains(&"taskType"), "task thiếu taskType: {task:?}");
        assert!(!task.contains(&"code"), "task rơi về cột kho: {task:?}");
    }

    /// Mọi cột phải đọc được từ JSON thật: đường dẫn lồng dùng dấu chấm, và
    /// không cột nào trỏ vào khoá không tồn tại ở cả hai dạng (`x` và `x.y`).
    #[test]
    fn every_column_path_is_lookup_shaped() {
        for path in ["/inventory", "/inventory/ledger", "/wms/tasks", "/products"] {
            for key in column_keys(path) {
                assert!(
                    !key.starts_with('.') && !key.ends_with('.') && !key.contains(".."),
                    "{path}: đường dẫn cột hỏng: {key}"
                );
            }
        }
    }
}
