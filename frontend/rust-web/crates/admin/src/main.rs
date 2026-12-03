use leptos::mount::mount_to_body;

fn main() {
    mount_to_body(|| {
        leptos::prelude::view! { <main></main> }
    });
}
