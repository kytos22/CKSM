const metrics = {
  keyboard: ["connection", "profile", "polling", "game_mode", "brightness"],
  mouse: ["battery", "charge", "connection", "dpi_x", "dpi_y", "polling", "profile"],
  headset: ["battery", "charge", "connection", "volume", "mix"],
};

const strings = {
  en: {
    keyboard: "Keyboard",
    mouse: "Mouse",
    headset: "Headset",
    headset_base: "A50 base",
    headset_connection: "Base station connection",
    connection: "Connection",
    battery: "Battery",
    charge: "Battery status",
    dpi_x: "X sensitivity",
    dpi_y: "Y sensitivity",
    polling: "Report rate",
    profile: "Onboard profile",
    game_mode: "Game Mode",
    brightness: "Backlight brightness",
    volume: "Headset volume",
    mix: "Game / voice mix",
    device: "Device",
    metric: "Show",
    help: "Open SPM and register the device there. Pressing the key requests a refresh.",
    connected: "Online",
    disconnected: "Offline",
    waiting: "Waiting",
    unregistered: "Unregistered",
    unavailable: "No reading",
    closed: "Open SPM",
  },
  es: {
    keyboard: "Teclado",
    mouse: "Ratón",
    headset: "Auriculares",
    headset_base: "Base A50",
    headset_connection: "Conexión de la base",
    connection: "Conexión",
    battery: "Batería",
    charge: "Estado de carga",
    dpi_x: "Sensibilidad X",
    dpi_y: "Sensibilidad Y",
    polling: "Tasa de sondeo",
    profile: "Perfil integrado",
    game_mode: "Modo Juego",
    brightness: "Brillo del teclado",
    volume: "Volumen de auriculares",
    mix: "Mezcla juego / voz",
    device: "Dispositivo",
    metric: "Mostrar",
    help: "Abre SPM y registra allí el dispositivo. Pulsa la tecla para solicitar una actualización.",
    connected: "Conectado",
    disconnected: "Sin conexión",
    waiting: "En espera",
    unregistered: "Sin registrar",
    unavailable: "Sin lectura",
    closed: "Abre SPM",
  },
};

function locale(language) {
  return String(language).toLowerCase().startsWith("es") ? "es" : "en";
}

function normalizeSettings(settings) {
  const device = Object.hasOwn(metrics, settings?.device) ? settings.device : "headset";
  const available = metrics[device];
  return { device, metric: available.includes(settings?.metric) ? settings.metric : available[0] };
}

function levelFor(metric, reading) {
  if (metric === "volume") {
    const steps = /^(\d{1,2})\/21$/.exec(reading);
    if (steps && Number(steps[1]) <= 21) return Number(steps[1]) / 21;
    return null;
  }
  const format = metric === "brightness" ? /^(\d{1,3}(?:[.,]\d)?)\s*%$/ : /^(\d{1,3})\s*%$/;
  const percent = format.exec(reading);
  if (!percent) return null;
  const value = Number(percent[1].replace(",", "."));
  return value <= 100 ? value / 100 : null;
}

function display(snapshot, settings, language) {
  const dictionary = strings[language];
  if (!snapshot) {
    return { title: `SPM\n${dictionary.closed}`, style: "idle" };
  }
  const device = snapshot.devices?.[settings.device];
  let heading = dictionary[settings.device];
  if (settings.device === "headset") {
    heading = settings.metric === "connection" ? dictionary.headset_base : "A50";
  }
  if (!device || !["connected", "disconnected", "waiting", "unregistered"].includes(device.state)) {
    return { title: `${heading}\n${dictionary.unavailable}`, style: "idle" };
  }
  if (device.state !== "connected") {
    return {
      title: `${heading}\n${dictionary[device.state]}`,
      style: device.state === "waiting" ? "warning" : "idle",
    };
  }
  if (settings.metric === "connection") {
    return { title: `${heading}\n${dictionary.connected}`, style: "active" };
  }
  const reading = device.metrics?.[settings.metric]?.[language];
  if (typeof reading !== "string" || reading.length > 40) {
    return { title: `${heading}\n${dictionary.unavailable}`, style: "idle" };
  }
  const metric = settings.metric;
  if (["battery", "brightness", "volume"].includes(metric)) {
    const level = levelFor(metric, reading);
    if (level === null) return { title: `${heading}\n${dictionary.unavailable}`, style: "idle" };
    const charging = metric === "battery" && ["Charging", "Slow charging", "Docked / charging"]
      .includes(device.metrics?.charge?.en);
    const caption = metric === "brightness" ? "K70" : heading.toUpperCase();
    return { title: "", meter: { metric, level, caption, value: reading, charging } };
  }
  return { title: `${heading}\n${reading}`, style: "active" };
}
globalThis.SpmDeckSettings = { metrics, strings, locale, normalizeSettings, display };
