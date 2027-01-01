//! В полях WebView2 оставляем штатные действия с текстом. Имена команд не зависят от языка.
fn editing_command(name: &str) -> bool {
    matches!(
        name,
        "undo"
            | "redo"
            | "cut"
            | "copy"
            | "paste"
            | "pasteAsPlainText"
            | "delete"
            | "selectAll"
            | "spellCheck"
    )
}

#[cfg(windows)]
use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2_11, ICoreWebView2ContextMenuRequestedEventArgs, ICoreWebView2Controller,
};

#[cfg(windows)]
#[allow(unsafe_code)]
fn filter(args: &ICoreWebView2ContextMenuRequestedEventArgs) -> windows::core::Result<()> {
    use windows::core::{BOOL, PWSTR};
    // SAFETY: Событие выполняется синхронно в потоке WebView2. Все выходные указатели
    // действуют до конца вызова. Строка Name переходит во владение take_pwstr ровно один раз.
    unsafe {
        let mut editable = BOOL::default();
        args.ContextMenuTarget()?.IsEditable(&mut editable)?;
        if !editable.as_bool() {
            return Ok(());
        }
        let items = args.MenuItems()?;
        let mut count = 0;
        items.Count(&mut count)?;
        for index in (0..count).rev() {
            let mut name = PWSTR::null();
            items.GetValueAtIndex(index)?.Name(&mut name)?;
            if !editing_command(&webview2_com::take_pwstr(name)) {
                items.RemoveValueAtIndex(index)?;
            }
        }
        items.Count(&mut count)?;
        if count == 0 {
            args.SetHandled(true)?;
        }
    }
    Ok(())
}

#[cfg(windows)]
#[allow(unsafe_code)]
pub(super) fn install(controller: &ICoreWebView2Controller) -> windows::core::Result<()> {
    use webview2_com::ContextMenuRequestedEventHandler;
    use windows::core::Interface;

    let handler = ContextMenuRequestedEventHandler::create(Box::new(|_, args| {
        if let Some(args) = args {
            filter(&args)?;
        }
        Ok(())
    }));
    // SAFETY: Tauri передаёт контроллер в потоке окна. Подписка живёт вместе с WebView2,
    // обработчик не удерживает ссылок на окно или контроллер.
    unsafe {
        let view: ICoreWebView2_11 = controller.CoreWebView2()?.cast()?;
        let mut token = 0;
        view.add_ContextMenuRequested(&handler, &mut token)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::editing_command;

    #[test]
    fn editable_menu_keeps_text_commands_without_browser_actions() {
        for name in [
            "undo",
            "redo",
            "cut",
            "copy",
            "paste",
            "pasteAsPlainText",
            "delete",
            "selectAll",
            "spellCheck",
        ] {
            assert!(editing_command(name), "{name}");
        }
        for name in [
            "importPasswords",
            "openInMicrosoftEdge",
            "openLinkInNewWindow",
            "saveAs",
            "copyLink",
            "extension",
            "custom",
            "",
            "newBrowserAction",
        ] {
            assert!(!editing_command(name), "{name}");
        }
    }
}
