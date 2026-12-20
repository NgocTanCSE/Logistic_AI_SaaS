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

//! CRUD kho và sản phẩm (WMS master data).
//!
//! Xoá dùng route `soft-delete` riêng của backend, không gửi DELETE vào
//! `/warehouses/{id}` (route đó không tồn tại).

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};

use shared::api;
use shared::auth::{self, Portal};
use shell::{Cell, ColumnDef, CrudConfig, FormField, ResourcePage};
use ui::{Button, ButtonVariant, DefinitionList, Drawer, PartialBanner, StatusTone, Textarea};

const WAREHOUSE_FIELDS: &[FormField] = &[
    FormField::text("Mã kho", "code", true, "KHO-HCM-01"),
    FormField::text("Tên kho", "name", true, "Kho trung tâm Hồ Chí Minh"),
    FormField::text("Địa chỉ", "address", true, "KCN Tân Bình, TP.HCM"),
    FormField::text("Quản lý", "managerId", false, "user-1"),
    FormField::select(
        "Trạng thái",
        "status",
        false,
        &[
            ("ACTIVE", "Đang hoạt động"),
            ("INACTIVE", "Ngừng hoạt động"),
        ],
    ),
];

const PRODUCT_FIELDS: &[FormField] = &[
    FormField::text("SKU", "sku", true, "SP-ARO-001"),
    FormField::text("Tên sản phẩm", "name", true, "Áo thun cotton nam"),
    FormField::text("Barcode", "barcode", false, "893..."),
    FormField::number("Khối lượng (kg)", "weightKg", true),
    FormField::number("Thể tích (m³)", "volumeCbm", true),
    FormField::textarea("Mô tả", "description"),
    FormField::select(
        "Trạng thái",
        "status",
        false,
        &[("ACTIVE", "Đang bán"), ("INACTIVE", "Ngừng bán")],
    ),
];

#[component]
pub fn Warehouses() -> impl IntoView {
    let extra = view! {
        <div class="mt-3 mb-4">
            <a
                href=Portal::Warehouse.href("/warehouses/locations")
                class="inline-flex items-center gap-1.5 text-[12px] font-medium text-accent hover:underline"
            >
                "Cấu hình khu vực, dãy kệ và bin"
            </a>
        </div>
    }
    .into_any();

    view! {
        <ResourcePage
            eyebrow="KHO · KHO BÃI"
            title="Kho bãi"
            description="Danh sách kho thuộc tenant."
            endpoint="/warehouses?limit=200"
            portal=Portal::Warehouse
            columns=vec![
                ColumnDef::new("Mã kho", Cell::Mono("code")),
                ColumnDef::new("Tên kho", Cell::Text("name")),
                ColumnDef::new("Địa chỉ", Cell::Text("address")).compact(),
                ColumnDef::new("Trạng thái", Cell::Text("status")),
                ColumnDef::new("Tạo lúc", Cell::DateTime("createdAt")).least(),
            ]
            status_key="status"
            status_options=vec!["ACTIVE".to_string(), "INACTIVE".to_string()]
            empty_title="Chưa có kho"
            empty_description="Tạo kho đầu tiên để bắt đầu nhận hàng."
            extra=extra
            crud=CrudConfig {
                delete_path: "/warehouses/{id}/soft-delete",
                delete_method: "PATCH",
                ..CrudConfig::new(WAREHOUSE_FIELDS)
            }
            // Backend đòi `warehouses:manage` (`tenant_units.rs:606,624`);
            // WAREHOUSE_STAFF không có quyền này nên không được thấy nút ghi.
            .with_write_permission("warehouses:manage")
        />
    }
}

fn header_key(value: &str) -> String {
    // Bỏ dấu tiếng Việt trước khi so tên cột: "Tên SP" phải khớp `tensp`.
    let no_marks = value
        .chars()
        .map(|ch| match ch {
            'à' | 'á' | 'ạ' | 'ả' | 'ã' | 'â' | 'ầ' | 'ấ' | 'ậ' | 'ẩ' | 'ẫ' | 'ă' | 'ằ' | 'ắ'
            | 'ặ' | 'ẳ' | 'ẵ' | 'À' | 'Á' | 'Ạ' | 'Ả' | 'Ã' | 'Â' | 'Ầ' | 'Ấ' | 'Ậ' | 'Ẩ' | 'Ẫ'
            | 'Ă' | 'Ằ' | 'Ắ' | 'Ặ' | 'Ẳ' | 'Ẵ' => 'a',
            'è' | 'é' | 'ẹ' | 'ẻ' | 'ẽ' | 'ê' | 'ề' | 'ế' | 'ệ' | 'ể' | 'ễ' | 'È' | 'É' | 'Ẹ'
            | 'Ẻ' | 'Ẽ' | 'Ê' | 'Ề' | 'Ế' | 'Ệ' | 'Ể' | 'Ễ' => 'e',
            'ì' | 'í' | 'ị' | 'ỉ' | 'ĩ' | 'Ì' | 'Í' | 'Ị' | 'Ỉ' | 'Ĩ' => 'i',
            'ò' | 'ó' | 'ọ' | 'ỏ' | 'õ' | 'ô' | 'ồ' | 'ố' | 'ộ' | 'ổ' | 'ỗ' | 'ơ' | 'ờ' | 'ớ'
            | 'ợ' | 'ở' | 'ỡ' | 'Ò' | 'Ó' | 'Ọ' | 'Ỏ' | 'Õ' | 'Ô' | 'Ồ' | 'Ố' | 'Ộ' | 'Ổ' | 'Ỗ'
            | 'Ơ' | 'Ờ' | 'Ớ' | 'Ợ' | 'Ở' | 'Ỡ' => 'o',
            'ù' | 'ú' | 'ụ' | 'ủ' | 'ũ' | 'ư' | 'ừ' | 'ứ' | 'ự' | 'ử' | 'ữ' | 'Ù' | 'Ú' | 'Ụ'
            | 'Ủ' | 'Ũ' | 'Ư' | 'Ừ' | 'Ứ' | 'Ự' | 'Ử' | 'Ữ' => 'u',
            'ỳ' | 'ý' | 'ỵ' | 'ỷ' | 'ỹ' | 'Ỳ' | 'Ý' | 'Ỵ' | 'Ỷ' | 'Ỹ' => 'y',
            'đ' | 'Đ' => 'd',
            other => other,
        })
        .collect::<String>();
    no_marks
        .chars()
        .filter(|ch| {
            !matches!(
                ch,
                '_' | ' ' | '-' | '\u{0300}' | '\u{0301}' | '\u{0303}' | '\u{0309}' | '\u{0323}'
            )
        })
        .collect::<String>()
        .trim_matches('"')
        .to_lowercase()
}

fn normalize_header(value: &str) -> String {
    header_key(value)
}

fn split_csv_line(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();

    while let Some(ch) = chars.next() {
        match ch {
            '"' if quoted && chars.peek() == Some(&'"') => {
                current.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            ',' if !quoted => {
                fields.push(current.trim().to_string());
                current.clear();
            }
            _ => current.push(ch),
        }
    }
    fields.push(current.trim().to_string());
    fields
}

fn parse_import_payload(text: &str) -> Result<Vec<Value>, String> {
    // Thân `POST /products/import` là `{ items: [...] }`; hàm này trả đúng mảng
    // phải nằm trong `items` — JSON array, object `{ "items": [...] }` hoặc CSV.
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("Dán JSON hoặc CSV sản phẩm trước khi nhập.".to_string());
    }

    if trimmed.starts_with('[') || trimmed.starts_with('{') {
        let value = serde_json::from_str::<Value>(trimmed)
            .map_err(|_| "Nội dung không phải JSON hợp lệ.".to_string())?;
        let items = if let Some(array) = value.as_array() {
            array.clone()
        } else if let Some(items) = value.get("items").and_then(Value::as_array) {
            items.clone()
        } else {
            return Err("JSON phải là mảng hoặc object có mảng `items`.".to_string());
        };
        if items.is_empty() {
            return Err("Danh sách `items` đang trống.".to_string());
        }
        return Ok(items);
    }

    // Dòng tiêu đề đầu tiên; bỏ dòng trống để CSV dán từ bảng tính không đọc
    // nhầm khoảng trắng đầu thành tên cột.
    let mut lines = text
        .lines()
        .enumerate()
        .filter(|(_, line)| !line.trim().is_empty());
    let Some((_, header_line)) = lines.next() else {
        return Err("Nội dung CSV đang trống.".to_string());
    };
    let headers: Vec<String> = split_csv_line(header_line)
        .into_iter()
        .map(|header| normalize_header(&header))
        .collect();
    let find = |names: &[&str]| {
        headers
            .iter()
            .position(|header| names.contains(&header.as_str()))
    };
    let _sku = find(&["sku", "masku"])
        .ok_or_else(|| "Thiếu cột `sku` trong dòng tiêu đề CSV.".to_string())?;
    // `header_key` bỏ dấu tiếng Việt nên alias cũng phải viết dạng không dấu.
    let _name = find(&["name", "ten", "tensp", "tensanpham"])
        .ok_or_else(|| "Thiếu cột `name` trong dòng tiêu đề CSV.".to_string())?;
    let barcode = find(&["barcode", "mavach"]);
    let category = find(&["categoryid", "danhmuc"]);
    let weight = find(&["weightkg", "kholuong"]);
    let volume = find(&["volumecbm", "thetich", "thetic"]);
    let description = find(&["description", "mota"]);

    let mut items = Vec::new();
    for (_, line) in lines {
        let fields = split_csv_line(line);
        let read = |index: Option<usize>| -> String {
            index
                .map(|index| fields.get(index).map(String::as_str).unwrap_or_default())
                .unwrap_or_default()
                .to_string()
        };
        let mut row = json!({
            "sku": read(Some(_sku)),
            "name": read(Some(_name)),
        });
        if let Some(object) = row.as_object_mut() {
            let barcode_value = read(barcode);
            if !barcode_value.is_empty() {
                object.insert("barcode".to_string(), Value::String(barcode_value));
            }
            let category_value = read(category);
            if !category_value.is_empty() {
                object.insert("categoryId".to_string(), Value::String(category_value));
            }
            let weight_value = read(weight);
            if !weight_value.is_empty() {
                object.insert("weightKg".to_string(), Value::String(weight_value));
            }
            let volume_value = read(volume);
            if !volume_value.is_empty() {
                object.insert("volumeCbm".to_string(), Value::String(volume_value));
            }
            let description_value = read(description);
            if !description_value.is_empty() {
                object.insert("description".to_string(), Value::String(description_value));
            }
        }
        items.push(row);
    }
    if items.is_empty() {
        return Err("Không có dòng dữ liệu nào sau dòng tiêu đề.".to_string());
    }
    Ok(items)
}

/// Nhập sản phẩm hàng loạt qua `POST /products/import`.
///
/// Route đòi `inventory:adjust` và app `wms`; trang `Products` chỉ gắn khối
/// này khi tài khoản có quyền đó.
#[component]
fn ProductImport(on_done: Callback<()>) -> impl IntoView {
    let (open, set_open) = signal(false);
    let (text, set_text) = signal(String::new());
    let (saving, set_saving) = signal(false);
    let (error, set_error) = signal(None::<String>);
    let (result, set_result) = signal(None::<Value>);

    let open_form = Callback::new(move |_: ()| {
        set_text.set(String::new());
        set_error.set(None);
        set_result.set(None);
        set_open.set(true);
    });

    let submit = Callback::new(move |_: ()| {
        if saving.get_untracked() {
            return;
        }
        let raw = text.get_untracked();
        let items = match parse_import_payload(&raw) {
            Ok(items) => items,
            Err(message) => {
                set_error.set(Some(message));
                return;
            }
        };
        set_saving.set(true);
        set_error.set(None);
        set_result.set(None);
        spawn_local(async move {
            let body = json!({ "items": Value::Array(items) });
            match api::post(Portal::Warehouse, "/products/import", &body).await {
                Ok(value) => {
                    set_result.set(Some(value.clone()));
                    on_done.run(());
                }
                Err(err) => set_error.set(Some(err.message())),
            }
            set_saving.set(false);
        });
    });

    view! {
        <div class="mb-4 flex flex-wrap items-center gap-2 border-b border-line pb-4">
            <Button variant=ButtonVariant::Secondary on_click=open_form>
                "Nhập sản phẩm"
            </Button>
            <span class="text-[11px] text-ink-faint">
                "Nhập hàng loạt bằng JSON hoặc CSV dán vào ô."
            </span>
        </div>

        <Drawer
            open=Signal::derive(move || open.get())
            title="Nhập sản phẩm"
            on_close=Callback::new(move |_: ()| {
                if !saving.get_untracked() {
                    set_open.set(false);
                }
            })
        >
            <div class="flex flex-col gap-3">
                <p class="text-[12px] leading-5 text-ink-soft">
                    "Dán mảng JSON (`[{\"sku\":\"SP-01\",\"name\":\"Áo\"}]`), object `{ \"items\": [...] }`, "
                    "hoặc CSV có dòng tiêu đề `sku,name,barcode,categoryId,weightKg,volumeCbm,description`."
                </p>
                <Textarea
                    id="product-import-text"
                    label="Dữ liệu nhập"
                    value=text.get()
                    disabled=saving.get()
                    on_input=Callback::new(move |value: String| {
                        set_text.set(value);
                        set_error.set(None);
                    })
                />
                {move || error.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                })}
                {move || result.get().map(|value| {
                    let created = value.get("created").and_then(Value::as_i64).unwrap_or(0);
                    let updated = value.get("updated").and_then(Value::as_i64).unwrap_or(0);
                    let failed = value
                        .get("failed")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default();
                    let mut rows = vec![
                        ("Đã tạo mới".to_string(), created.to_string()),
                        ("Đã cập nhật".to_string(), updated.to_string()),
                        ("Dòng lỗi".to_string(), failed.len().to_string()),
                    ];
                    // `failed` có thể rất dài; liệt kê tối đa 20 dòng lỗi đầu để
                    // Drawer không cao vô hạn.
                    for failure in failed.iter().take(20) {
                        let row = failure.get("row").and_then(Value::as_i64).unwrap_or(0);
                        let message = failure
                            .get("message")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string();
                        rows.push((format!("Dòng {row}"), message));
                    }
                    if failed.len() > 20 {
                        rows.push((
                            "Còn nữa".to_string(),
                            format!("… và {} dòng lỗi khác.", failed.len() - 20),
                        ));
                    }
                    let warning = if created + updated == 0 && !failed.is_empty() {
                        "Không có dòng nào được nhập; kiểm tra các dòng lỗi bên dưới.".to_string()
                    } else if failed.is_empty() {
                        "Đã nhập xong.".to_string()
                    } else {
                        format!(
                            "Đã nhập {} dòng, còn {} dòng lỗi.",
                            created + updated,
                            failed.len()
                        )
                    };
                    view! {
                        <div class="space-y-2">
                            <PartialBanner tone=if failed.is_empty() {
                                StatusTone::Success
                            } else {
                                StatusTone::Warning
                            }>
                                {warning}
                            </PartialBanner>
                            <DefinitionList items=rows />
                        </div>
                    }
                })}
                <div class="mt-2 flex items-center justify-end gap-2">
                    <Button
                        variant=ButtonVariant::Secondary
                        on_click=Callback::new(move |_: ()| set_open.set(false))
                    >
                        "Đóng"
                    </Button>
                    <Button
                        variant=ButtonVariant::Primary
                        disabled=saving.get()
                        on_click=submit
                    >
                        {move || if saving.get() { "Đang nhập…" } else { "Nhập" }}
                    </Button>
                </div>
            </div>
        </Drawer>
    }
}

#[component]
pub fn Products() -> impl IntoView {
    let can_import =
        auth::current(Portal::Warehouse).is_some_and(|session| session.allows("inventory:adjust"));
    let (generation, set_generation) = signal(0_u32);
    let extra = if can_import {
        view! {
            <ProductImport on_done=Callback::new(move |_: ()| {
                set_generation.update(|value| *value += 1);
            }) />
        }
        .into_any()
    } else {
        view! { <div class="hidden"></div> }.into_any()
    };

    view! {
        <ResourcePage
            reload_token=Signal::derive(move || generation.get())
            extra=extra
            eyebrow="KHO · WMS"
            title="Sản phẩm"
            description="Danh mục SKU và thuộc tính đóng gói."
            endpoint="/products?limit=200"
            portal=Portal::Warehouse
            columns=vec![
                ColumnDef::new("SKU", Cell::Mono("sku")),
                ColumnDef::new("Tên", Cell::Text("name")),
                ColumnDef::new("Barcode", Cell::Mono("barcode")).least(),
                ColumnDef::new("Khối lượng (kg)", Cell::Number("weightKg")).compact(),
                ColumnDef::new("Thể tích (m³)", Cell::Number("volumeCbm")).least(),
                ColumnDef::new("Trạng thái", Cell::Text("status")),
            ]
            status_key="status"
            status_options=vec!["ACTIVE".to_string(), "INACTIVE".to_string()]
            empty_title="Chưa có sản phẩm"
            empty_description="Tạo SKU để bắt đầu dùng WMS."
            crud=CrudConfig {
                delete_path: "/products/{id}/soft-delete",
                delete_method: "PATCH",
                ..CrudConfig::new(PRODUCT_FIELDS)
            }
            .with_write_permission("inventory:adjust")
        />
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_import_payload_accepts_json_array_and_items_object() {
        let array = r#"[{"sku":"SP-01","name":"Áo","weightKg":0.4}]"#;
        let items = parse_import_payload(array).expect("array");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["sku"], "SP-01");
        assert_eq!(items[0]["weightKg"], 0.4);

        let wrapped = r#"{"items":[{"sku":"SP-02","name":"Quần","categoryId":"CAT-1"}]}"#;
        let items = parse_import_payload(wrapped).expect("items object");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["categoryId"], "CAT-1");
    }

    #[test]
    fn parse_import_payload_rejects_invalid_json_and_empty_items() {
        assert!(parse_import_payload("   ").is_err());
        assert!(parse_import_payload("[not json").is_err());
        assert!(parse_import_payload("{\"items\":[]}").is_err());
        assert!(parse_import_payload("{\"sku\":\"SP-01\"}").is_err());
    }

    #[test]
    fn parse_import_payload_reads_csv_with_quotes_and_aliases() {
        // "Tên SP" (có dấu) khớp alias `tensp` sau khi bỏ dấu; "Category ID" và
        // "weight_kg" bỏ dấu cách/gạch dưới qua `normalize_header`.
        let csv = "SKU,Tên SP,Barcode,Category ID,weight_kg,VolumeCbm,description\n\
                   SP-01,\"Áo, cotton\",8930001,CAT-1,0.4,0.002,\"Màu \"\"trắng\"\"\"\n\
                   SP-02,Quần,,,,,\n";
        let items = parse_import_payload(csv).expect("csv");
        assert_eq!(items.len(), 2);
        assert_eq!(items[0]["sku"], "SP-01");
        assert_eq!(items[0]["name"], "Áo, cotton");
        assert_eq!(items[0]["barcode"], "8930001");
        assert_eq!(items[0]["categoryId"], "CAT-1");
        assert_eq!(items[0]["weightKg"], "0.4");
        assert_eq!(items[0]["volumeCbm"], "0.002");
        assert_eq!(items[0]["description"], "Màu \"trắng\"");
        assert_eq!(items[1]["sku"], "SP-02");
        assert!(items[1].get("barcode").is_none());
    }

    #[test]
    fn parse_import_payload_requires_sku_and_name_columns() {
        assert!(parse_import_payload("sku,barcode\nSP-01,893").is_err());
        assert!(parse_import_payload("sku,name\n").is_err());
    }
}
