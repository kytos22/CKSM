// Stream Deck calls this global once when the property inspector opens.
globalThis.connectElgatoStreamDeckSocket = (port, context, registerEvent, infoJSON, actionJSON) => {
  const { locale, metrics, normalizeSettings, strings } = globalThis.SpmDeckSettings;
  const language = locale(JSON.parse(infoJSON).application?.language);
  document.documentElement.lang = language;
  const dictionary = strings[language];
  document.getElementById("device-label").textContent = dictionary.device;
  document.getElementById("metric-label").textContent = dictionary.metric;
  document.getElementById("help").textContent = dictionary.help;
  const device = document.getElementById("device");
  const metric = document.getElementById("metric");
  function populate(settings) {
    device.value = settings.device;
    metric.replaceChildren(...metrics[settings.device].map((id) => {
      const label = settings.device === "headset" && id === "connection" ? "headset_connection" : id;
      return new Option(dictionary[label], id);
    }));
    metric.value = settings.metric;
  }
  device.replaceChildren(...Object.keys(metrics).map((id) => new Option(dictionary[id], id)));
  populate(normalizeSettings(JSON.parse(actionJSON).payload?.settings));

  const socket = new WebSocket(`ws://127.0.0.1:${port}`);
  socket.addEventListener("open", () => {
    socket.send(JSON.stringify({ event: registerEvent, uuid: context }));
    socket.send(JSON.stringify({ event: "getSettings", context }));
  });
  socket.addEventListener("message", ({ data }) => {
    const message = JSON.parse(String(data));
    if (message.event === "didReceiveSettings") {
      populate(normalizeSettings(message.payload?.settings));
    }
  });
  function save() {
    if (socket.readyState !== WebSocket.OPEN) return;
    const settings = normalizeSettings({ device: device.value, metric: metric.value });
    populate(settings);
    socket.send(JSON.stringify({ event: "setSettings", context, payload: settings }));
  }
  device.addEventListener("change", save);
  metric.addEventListener("change", save);
};
