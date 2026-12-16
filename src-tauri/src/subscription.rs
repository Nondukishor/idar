//! StoreKit owns the entitlement. No payment or receipt data enters the webview.
use std::ffi::{CStr, CString, c_char};
use tauri::async_runtime::{Sender, channel};

unsafe extern "C" {
    pub fn idar_listen();
    fn idar_store(
        action: *const c_char,
        context: usize,
        reply: extern "C" fn(usize, *const c_char),
    );
}

extern "C" fn reply(context: usize, result: *const c_char) {
    // Swift calls once per request, with a valid string for this call only.
    let sender = unsafe { Box::from_raw(context as *mut Sender<String>) };
    let value = unsafe { CStr::from_ptr(result) }
        .to_string_lossy()
        .into_owned();
    let _ = sender.try_send(value);
}

pub async fn request(action: &str) -> super::Reply<String> {
    let action = CString::new(action).map_err(|_| "Invalid Store action.")?;
    let (tx, mut rx) = channel::<String>(1);
    // Swift copies the action synchronously and owns the sender until reply.
    unsafe { idar_store(action.as_ptr(), Box::into_raw(Box::new(tx)) as usize, reply) };
    match rx.recv().await {
        Some(value) if value != "unavailable" => Ok(value),
        _ => Err("The App Store could not verify IDAR Annual. Try again later."),
    }
}
