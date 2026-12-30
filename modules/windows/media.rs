use super::*;
use base64::Engine;
fn media_status(
    session: &windows::Media::Control::GlobalSystemMediaTransportControlsSession,
) -> Result<Value> {
    use windows::Media::Control::GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status;
    let props = session
        .TryGetMediaPropertiesAsync()
        .and_then(|v| v.get())
        .map_err(err)?;
    let playing = session
        .GetPlaybackInfo()
        .and_then(|p| p.PlaybackStatus())
        .map_err(err)?
        == Status::Playing;
    let timeline = session.GetTimelineProperties().ok();
    Ok(
        json!({"playing":playing,"track":props.Title().map_err(err)?.to_string(),"artist":props.Artist().map_err(err)?.to_string(),"album":props.AlbumTitle().map_err(err)?.to_string(),
        "position_sec":timeline.as_ref().and_then(|v|v.Position().ok()).map(|v|v.Duration/10000000),
        "duration_sec":timeline.and_then(|v|v.EndTime().ok()).map(|v|v.Duration/10000000)}),
    )
}
pub fn media(cmd: &str) -> Result<Value> {
    use windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager as Manager;
    let session = Manager::RequestAsync()
        .map_err(err)?
        .get()
        .map_err(err)?
        .GetCurrentSession()
        .map_err(|_| {
            "Нет активного плеера Windows. Для выбора песни используйте play_music.".to_string()
        })?;
    if let Some(action) = cmd.strip_prefix("assistant:") {
        let accepted = match action {
            "play" | "resume" => session.TryPlayAsync(),
            "stop" => session.TryStopAsync(),
            "pause" => session.TryPauseAsync(),
            "next" => session.TrySkipNextAsync(),
            "prev" => session.TrySkipPreviousAsync(),
            "status" => return media_status(&session),
            _ => return Err("Неизвестная команда плеера".into()),
        }
        .map_err(err)?
        .get()
        .map_err(err)?;
        if !accepted {
            return Err("Плеер отклонил команду".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(450));
        let status = media_status(&session)?;
        if matches!(action, "resume" | "play" | "pause" | "stop")
            && status["playing"] != matches!(action, "resume" | "play")
        {
            return Err("Плеер не подтвердил изменение состояния".into());
        }
        return Ok(status);
    }
    match cmd {
        "prev" => {
            session
                .TrySkipPreviousAsync()
                .map_err(err)?
                .get()
                .map_err(err)?;
        }
        "play" => {
            session
                .TryTogglePlayPauseAsync()
                .map_err(err)?
                .get()
                .map_err(err)?;
        }
        "next" => {
            session
                .TrySkipNextAsync()
                .map_err(err)?
                .get()
                .map_err(err)?;
        }
        _ => (),
    }
    let p = session
        .TryGetMediaPropertiesAsync()
        .map_err(err)?
        .get()
        .map_err(err)?;
    let cover = (|| -> Option<String> {
        use windows::Storage::Streams::DataReader;
        let stream = p.Thumbnail().ok()?.OpenReadAsync().ok()?.get().ok()?;
        let size = stream.Size().ok()?;
        if size == 0 || size > 4_000_000 {
            return None;
        }
        let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0).ok()?).ok()?;
        let mut bytes = vec![0; reader.LoadAsync(size as u32).ok()?.get().ok()? as usize];
        reader.ReadBytes(&mut bytes).ok()?;
        let img = image::load_from_memory(&bytes).ok()?.thumbnail(240, 240);
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).ok()?;
        Some(format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(out.into_inner())
        ))
    })();
    Ok(
        json!({"playing":session.GetPlaybackInfo().and_then(|p|p.PlaybackStatus()).is_ok_and(|s|s==windows::Media::Control::GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing),"name":format!("{}\n{}",p.Title().map_err(err)?,p.Artist().map_err(err)?),"cover":cover}),
    )
}
