use super::*;

#[cfg(feature = "assistant")]
pub use mate_assistant::configure;

#[cfg(feature = "assistant")]
pub fn runtime<'a>(
    dispatch: &'a dyn Fn(protocol::Reply) -> Result<()>,
    request: &protocol::Request,
    mode: catalog::ApprovalMode,
) -> mate_assistant::Runtime<'a> {
    let host = mate_assistant::Host {
        settings: general::read,
        recall: memory::tool_recall,
        react: workspace::react,
    };
    mate_assistant::Runtime::new(host, dispatch, request, mode)
}

#[cfg(not(feature = "assistant"))]
pub fn configure(_: &General, _: bool, _: bool, _: &mut String) -> ai_mate_core::tools::ToolSet {
    Default::default()
}

#[tauri::command]
pub fn tool_decision(input: Input) -> Result<()> {
    #[cfg(feature = "assistant")]
    return mate_assistant::tool_decision(input);
    #[cfg(not(feature = "assistant"))]
    {
        let _ = input;
        Err("Инструменты ассистента отключены".into())
    }
}

#[tauri::command]
pub fn dictate() -> Result<()> {
    #[cfg(feature = "windows")]
    return mate_windows::input::dictate();
    #[cfg(not(feature = "windows"))]
    Err("Интеграции Windows отключены".into())
}
