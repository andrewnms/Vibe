//! What the Reels page's WKWebView needs that wry doesn't offer: the editing
//! commands kkode's shortcuts hand back to the page, the page's light or dark
//! look, and sheets for a page's alert(), confirm() and prompt().

use objc2::{msg_send, rc::Retained, runtime::AnyObject};
use objc2_foundation::{NSPoint, NSString};
use objc2_web_kit::WKWebView;

/// Run one of WebKit's editing commands, as the Edit menu would: copy, cut,
/// paste, selectAll, undo or redo.
pub fn edit(view: &WKWebView, command: &str) {
    let none: *const AnyObject = std::ptr::null();
    unsafe {
        match command {
            "copy" => { let _: () = msg_send![view, copy: none]; }
            "cut" => { let _: () = msg_send![view, cut: none]; }
            "paste" => { let _: () = msg_send![view, paste: none]; }
            "selectAll" => { let _: () = msg_send![view, selectAll: none]; }
            "undo" | "redo" => {
                let manager: *mut AnyObject = msg_send![view, undoManager];
                if !manager.is_null() {
                    if command == "undo" { let _: () = msg_send![manager, undo]; } else { let _: () = msg_send![manager, redo]; }
                }
            }
            _ => {}
        }
    }
}

/// Follow kkode's light or dark look, so `prefers-color-scheme` matches it.
pub fn set_dark(view: &WKWebView, dark: bool) {
    let name = NSString::from_str(if dark { "NSAppearanceNameDarkAqua" } else { "NSAppearanceNameAqua" });
    unsafe {
        let look: *mut AnyObject = msg_send![objc2::class!(NSAppearance), appearanceNamed: &*name];
        let _: () = msg_send![view, setAppearance: look];
    }
}

/// Teach wry's UI delegate to show a page's dialogs as sheets on kkode's
/// window; WKWebView otherwise drops alert() and answers confirm() with No.
/// WebKit checks what the delegate can do when it's set, so each new view
/// gets its delegate set again afterwards.
pub fn enable_dialogs(view: &WKWebView) {
    static ADDED: std::sync::Once = std::sync::Once::new();
    unsafe {
        let delegate: *mut AnyObject = msg_send![view, UIDelegate];
        if delegate.is_null() {
            return;
        }
        ADDED.call_once(|| {
            let cls: *const objc2::runtime::AnyClass = msg_send![delegate, class];
            let add = |name: &std::ffi::CStr, imp: objc2::runtime::Imp, types: &std::ffi::CStr| {
                objc2::ffi::class_addMethod(cls as *mut _, objc2::runtime::Sel::register(name), imp, types.as_ptr());
            };
            add(
                c"webView:runJavaScriptAlertPanelWithMessage:initiatedByFrame:completionHandler:",
                std::mem::transmute::<unsafe extern "C-unwind" fn(*mut AnyObject, objc2::runtime::Sel, *mut AnyObject, *mut NSString, *mut AnyObject, *mut block2::Block<dyn Fn()>), objc2::runtime::Imp>(alert_panel),
                c"v@:@@@@?",
            );
            add(
                c"webView:runJavaScriptConfirmPanelWithMessage:initiatedByFrame:completionHandler:",
                std::mem::transmute::<unsafe extern "C-unwind" fn(*mut AnyObject, objc2::runtime::Sel, *mut AnyObject, *mut NSString, *mut AnyObject, *mut block2::Block<dyn Fn(objc2::runtime::Bool)>), objc2::runtime::Imp>(confirm_panel),
                c"v@:@@@@?",
            );
            add(
                c"webView:runJavaScriptTextInputPanelWithPrompt:defaultText:initiatedByFrame:completionHandler:",
                std::mem::transmute::<unsafe extern "C-unwind" fn(*mut AnyObject, objc2::runtime::Sel, *mut AnyObject, *mut NSString, *mut NSString, *mut AnyObject, *mut block2::Block<dyn Fn(*mut NSString)>), objc2::runtime::Imp>(prompt_panel),
                c"v@:@@@@@?",
            );
        });
        let none: *const AnyObject = std::ptr::null();
        let _: () = msg_send![view, setUIDelegate: none];
        let _: () = msg_send![view, setUIDelegate: delegate];
    }
}

unsafe fn ns_string(s: *mut NSString) -> String {
    if s.is_null() { String::new() } else { unsafe { (*s).to_string() } }
}

/// Show an alert as a sheet on the view's window; `done` gets whether the
/// first button (OK) was chosen and, for a prompt, the text.
unsafe fn sheet(webview: *mut AnyObject, kind: &str, message: String, field: Option<String>, done: impl Fn(bool, Option<String>) + 'static) {
    unsafe {
        let alert: Retained<AnyObject> = msg_send![objc2::class!(NSAlert), new];
        let _: () = msg_send![&alert, setMessageText: &*NSString::from_str(&message)];
        let _: *mut AnyObject = msg_send![&alert, addButtonWithTitle: &*NSString::from_str("OK")];
        if kind != "alert" {
            let _: *mut AnyObject = msg_send![&alert, addButtonWithTitle: &*NSString::from_str("Cancel")];
        }
        let input: Option<Retained<AnyObject>> = field.map(|text| {
            let f: Retained<AnyObject> = msg_send![objc2::class!(NSTextField), textFieldWithString: &*NSString::from_str(&text)];
            let frame = objc2_foundation::NSRect::new(NSPoint::new(0., 0.), objc2_foundation::NSSize::new(260., 24.));
            let _: () = msg_send![&f, setFrame: frame];
            let _: () = msg_send![&alert, setAccessoryView: &*f];
            f
        });
        let window: *mut AnyObject = msg_send![webview, window];
        let finish = move |response: isize| {
            let text = input.as_ref().map(|f| {
                let s: *mut NSString = msg_send![&**f, stringValue];
                ns_string(s)
            });
            // NSAlertFirstButtonReturn
            done(response == 1000, text);
        };
        if window.is_null() {
            let response: isize = msg_send![&alert, runModal];
            finish(response);
        } else {
            let finish = std::cell::Cell::new(Some(finish));
            let handler = block2::RcBlock::new(move |response: isize| {
                if let Some(f) = finish.take() { f(response) }
            });
            let _: () = msg_send![&alert, beginSheetModalForWindow: window, completionHandler: &*handler];
        }
    }
}

unsafe extern "C-unwind" fn alert_panel(_: *mut AnyObject, _: objc2::runtime::Sel, webview: *mut AnyObject, message: *mut NSString, _: *mut AnyObject, handler: *mut block2::Block<dyn Fn()>) {
    unsafe {
        let handler = (*handler).copy();
        sheet(webview, "alert", ns_string(message), None, move |_, _| handler.call(()));
    }
}

unsafe extern "C-unwind" fn confirm_panel(_: *mut AnyObject, _: objc2::runtime::Sel, webview: *mut AnyObject, message: *mut NSString, _: *mut AnyObject, handler: *mut block2::Block<dyn Fn(objc2::runtime::Bool)>) {
    unsafe {
        let handler = (*handler).copy();
        sheet(webview, "confirm", ns_string(message), None, move |ok, _| handler.call((objc2::runtime::Bool::new(ok),)));
    }
}

unsafe extern "C-unwind" fn prompt_panel(_: *mut AnyObject, _: objc2::runtime::Sel, webview: *mut AnyObject, message: *mut NSString, default: *mut NSString, _: *mut AnyObject, handler: *mut block2::Block<dyn Fn(*mut NSString)>) {
    unsafe {
        let handler = (*handler).copy();
        sheet(webview, "prompt", ns_string(message), Some(ns_string(default)), move |ok, text| {
            match (ok, text) {
                (true, Some(t)) => {
                    let t = NSString::from_str(&t);
                    handler.call((Retained::as_ptr(&t) as *mut NSString,));
                }
                _ => handler.call((std::ptr::null_mut(),)),
            }
        });
    }
}

/// The web view behind wry's handle.
pub fn view_of(w: &wry::WebView) -> Retained<WKWebView> {
    use wry::WebViewExtMacOS;
    let v = w.webview();
    // WryWebView is a WKWebView subclass.
    Retained::into_super(v)
}
