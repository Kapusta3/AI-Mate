class SpaceStation extends Widget {
  static title = "Space Station 14";
  static icon = "";
  static source = "ss14";
  static interval = 60;

  render(servers, address) {
    const choices = servers
      .filter(s => s.address && s.statusData?.name)
      .sort((a,b) => b.statusData.players - a.statusData.players)
      .map(s => [s.address, s.statusData.name, s.statusData.players]);
    const server = servers.find(s => s.address === address);
    if (!server) return {
      choices, value: address ? "Нет в хабе" : "Выбрать сервер",
      caption: address || "Нажми, чтобы найти станцию"
    };
    const s = server.statusData;
    const max = s.soft_max_players || s.max_players;
    const elapsed = (Date.now() - Date.parse(s.round_start_time)) / 60000;
    return {
      choices,
      value: (s.players ?? "—") + (max ? " / " + max : "") + " онлайн",
      caption: s.name,
      details: [
        ["Адрес", address], ["Карта", s.map], ["Режим", s.preset],
        ["Раунд", s.round_id], ["В раунде", elapsed >= 0 ? Math.floor(elapsed) + " мин" : null],
        ["Метки", s.tags?.join(" · ")]
      ].filter(([,v]) => v != null && v !== "")
    };
  }
}
