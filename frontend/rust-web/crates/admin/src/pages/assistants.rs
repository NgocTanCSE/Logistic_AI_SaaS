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
use ui::{Button, ButtonVariant, EditorialPageHeader, EditorialSection, EmptyNote};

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
    #[prop(into)] placeholder: String,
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
            <EditorialPageHeader eyebrow=eyebrow title=title description=description />
            <div class="mt-6 max-w-2xl">
                <EditorialSection title="Hội thoại">
                    {move || {
                        let list = turns.get();
                        if list.is_empty() && !sending.get() {
                            return view! {
                                <EmptyNote>"Chưa có câu hỏi nào trong phiên này."</EmptyNote>
                            }.into_any();
                        }
                        view! {
                            <ul class="divide-y divide-line border-y border-line">
                                {list.into_iter().map(|turn| {
                                    let is_user = turn.role == "user";
                                    view! {
                                        <li class="py-2">
                                            <p class="text-[10px] uppercase tracking-[0.12em] text-ink-faint">
                                                {if is_user { "Bạn" } else { "Trợ lý" }}
                                            </p>
                                            <p class=if is_user {
                                                "mt-1 text-[12px] leading-5 text-ink"
                                            } else {
                                                "mt-1 whitespace-pre-wrap text-[12px] leading-5 text-ink-soft"
                                            }>{turn.content}</p>
                                        </li>
                                    }
                                }).collect_view()}
                            </ul>
                        }.into_any()
                    }}

                    {move || sending.get().then(|| view! {
                        <p class="mt-3 text-[11px] text-ink-faint">"Đang chờ trợ lý trả lời…"</p>
                    })}
                    {move || error.get().map(|message| view! {
                        <p role="alert" class="mt-3 border-l-2 border-danger py-1 pl-3 text-[11px] text-danger">
                            {message}
                        </p>
                    })}

                    <form class="mt-4 flex flex-col gap-3" on:submit=move |event| {
                        event.prevent_default();
                        submit.run(());
                    }>
                        <label class="flex flex-col gap-1">
                            <span class="text-[11px] font-medium text-ink-soft">"Câu hỏi"</span>
                            <textarea
                                class="h-20 w-full rounded-md border border-line bg-surface p-2.5 text-[12px] text-ink outline-none placeholder:text-ink-faint focus:border-accent focus:ring-2 focus:ring-accent/15"
                                placeholder=placeholder.clone()
                                disabled=sending.get()
                                prop:value=move || input.get()
                                on:input=move |event| set_input.set(event_target_value(&event))
                            ></textarea>
                        </label>
                        <Button
                            variant=ButtonVariant::Primary
                            disabled=sending.get()
                            on_click=submit
                        >
                            {move || if sending.get() { "Đang gửi…" } else { "Gửi câu hỏi" }}
                        </Button>
                    </form>
                </EditorialSection>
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
            placeholder="Ví dụ: tenant SunMart đang có bao nhiêu đơn chậm?"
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
            placeholder="Ví dụ: khách không nhận hàng thì ghi nhận thế nào?"
        />
    }
}
