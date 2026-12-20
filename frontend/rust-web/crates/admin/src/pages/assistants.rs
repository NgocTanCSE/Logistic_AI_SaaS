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

//! Trợ lý AI cho Super Admin: hỗ trợ khách hàng và trợ lý tài xế.
//!
//! Gọi thẳng AI Worker qua gateway (`POST /ai/v1/chat`), không có route riêng
//! trong core-api. Chưa cấu hình Worker ⇒ hiện lỗi kèm lý do; không bịa câu trả
//! lời. Lịch sử hội thoại chỉ giữ trong phiên trang, không ghi DB vì backend
//! chưa có bảng hội thoại.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};

use shared::api;
use shared::auth::Portal;
use ui::{Button, ButtonVariant, EmptyState, PageBar, Panel, PartialBanner, StatusTone, Textarea};

#[derive(Debug, Clone, PartialEq, Eq)]
struct Turn {
    role: &'static str,
    content: String,
}

#[component]
fn Chat(
    #[prop(into)] eyebrow: String,
    #[prop(into)] title: String,
    #[prop(into)] description: String,
    #[prop(into)] context: String,
    /// Gợi ý câu hỏi của **trang này**. Trước đây `Chat` viết cứng câu gợi ý
    /// của trang hỗ trợ khách hàng, nên trợ lý tài xế cũng mời hỏi về "tình
    /// trạng đơn, tồn kho" — sai việc.
    #[prop(into)]
    placeholder: String,
) -> impl IntoView {
    let (input, set_input) = signal(String::new());
    let (turns, set_turns) = signal(Vec::<Turn>::new());
    let (sending, set_sending) = signal(false);
    let (error, set_error) = signal(None::<String>);

    let submit = Callback::new(move |_: ()| {
        if sending.get_untracked() {
            return;
        }
        let question = input.get_untracked().trim().to_string();
        if question.is_empty() {
            return;
        }

        let history = turns.get_untracked();
        let mut messages: Vec<Value> = history
            .iter()
            .map(|turn| json!({ "role": turn.role, "content": turn.content }))
            .collect();
        messages.push(json!({ "role": "user", "content": question }));

        set_turns.update(|list| {
            list.push(Turn {
                role: "user",
                content: question.clone(),
            })
        });
        set_input.set(String::new());
        set_sending.set(true);
        set_error.set(None);

        let context = context.clone();
        spawn_local(async move {
            let body = json!({ "messages": messages, "context": context });
            match api::post(Portal::Admin, "/ai/v1/chat", &body).await {
                Ok(payload) => {
                    let answer = payload
                        .get("content")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .trim()
                        .to_string();
                    if answer.is_empty() {
                        set_error.set(Some(
                            "Máy chủ trả về nội dung rỗng. Thử lại sau.".to_string(),
                        ));
                    } else {
                        set_turns.update(|list| {
                            list.push(Turn {
                                role: "assistant",
                                content: answer,
                            })
                        });
                    }
                }
                Err(err) => set_error.set(Some(err.message())),
            }
            set_sending.set(false);
        });
    });

    view! {
        <section class="py-2">
            <PageBar eyebrow=eyebrow title=title description=description />

            <div class="mt-6 max-w-2xl">
                <Panel index="01" label="HỘI THOẠI" title="Hỏi và nhận trả lời">
                    {move || {
                        let list = turns.get();
                        if list.is_empty() && !sending.get() {
                            return view! {
                                <EmptyState
                                    title="Chưa có câu hỏi nào trong phiên này"
                                    description=placeholder.clone()
                                />
                            }
                            .into_any();
                        }
                        view! {
                            <div class="divide-y divide-line border-y border-line">
                                {list.into_iter().map(|turn| {
                                    let is_user = turn.role == "user";
                                    view! {
                                        <div class="py-2">
                                            <p class="text-[10px] uppercase tracking-[0.12em] text-ink-faint">
                                                {if is_user { "Bạn" } else { "Trợ lý" }}
                                            </p>
                                            <p class=if is_user {
                                                "mt-1 text-[12px] leading-5 text-ink"
                                            } else {
                                                "mt-1 whitespace-pre-wrap text-[12px] leading-5 text-ink-soft"
                                            }>{turn.content}</p>
                                        </div>
                                    }
                                }).collect_view()}
                            </div>
                        }
                        .into_any()
                    }}

                    {move || sending.get().then(|| view! {
                        <p class="mt-3 text-[11px] text-ink-faint">"Đang chờ trợ lý trả lời…"</p>
                    })}
                    {move || error.get().map(|message| view! {
                        <div class="mt-3">
                            <PartialBanner tone=StatusTone::Danger>
                                <span class="flex-1">{message}</span>
                            </PartialBanner>
                        </div>
                    })}

                    <form class="mt-4 flex flex-col gap-3" on:submit=move |event| {
                        event.prevent_default();
                        submit.run(());
                    }>
                        <Textarea
                            id="assistant-question"
                            label="Câu hỏi"
                            value=input.get()
                            disabled=sending.get()
                            on_input=Callback::new(move |value: String| set_input.set(value))
                        />
                        <Button
                            variant=ButtonVariant::Primary
                            disabled=sending.get()
                            on_click=submit
                        >
                            {move || if sending.get() { "Đang gửi…" } else { "Gửi câu hỏi" }}
                        </Button>
                    </form>
                </Panel>
            </div>
            <p class="mt-4 max-w-[62ch] text-[11px] leading-5 text-ink-faint">
                "Trợ lý chạy trên AI Worker. Chưa cấu hình Worker thì trang báo lỗi rõ ràng thay vì trả câu trả lời mẫu. "
                "Hội thoại không được lưu lại sau khi rời trang."
            </p>
        </section>
    }
}

#[component]
pub fn CustomerSupport() -> impl IntoView {
    view! {
        <Chat
            eyebrow="NỀN TẢNG · HỖ TRỢ"
            title="Hỗ trợ khách hàng"
            description="Hỏi về tình trạng đơn, tồn kho và vận chuyển của tenant."
            context="Bối cảnh: super admin đang xem toàn nền tảng."
            placeholder="Gõ câu hỏi về tình trạng đơn, tồn kho hoặc vận chuyển của một tenant."
        />
    }
}

#[component]
pub fn DriverAssistant() -> impl IntoView {
    view! {
        <Chat
            eyebrow="NỀN TẢNG · TÀI XẾ"
            title="Trợ lý tài xế"
            description="Giải đáp quy trình giao hàng, chứng từ và xử lý sự cố."
            context="Bối cảnh: trợ lý cho tài xế, trả lời ngắn gọn và thực hành được."
            placeholder="Gõ câu hỏi về quy trình giao hàng, chứng từ hoặc xử lý sự cố."
        />
    }
}
