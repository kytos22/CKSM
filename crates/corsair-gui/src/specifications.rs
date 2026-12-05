use crate::{
    home::HomeDevice,
    language::Language,
    peripherals::{Peripheral, Reading},
};

pub(crate) fn published(
    device: HomeDevice,
    mouse: Option<Peripheral>,
    language: Language,
) -> (Vec<Reading>, &'static str) {
    match device {
        HomeDevice::Keyboard => (
            vec![
                Reading::localized(
                    "Form factor",
                    "Formato",
                    "Tenkeyless (TKL)",
                    "TKL, sin teclado numérico",
                ),
                Reading::localized(
                    "Switches",
                    "Interruptores",
                    "MGX magnetic + MLX Plasma mechanical",
                    "MGX magnéticos y MLX Plasma mecánicos",
                ),
                Reading::localized(
                    "Magnetic keys",
                    "Teclas magnéticas",
                    "61 ANSI · 62 ISO · 65 JP · 4.1 mm travel · 30–55 gf",
                    "61 ANSI · 62 ISO · 65 JP · recorrido de 4,1 mm · 30–55 gf",
                ),
                Reading::localized(
                    "Magnetic actuation range",
                    "Rango de actuación magnética",
                    "0.1–4.0 mm · 0.1 mm steps",
                    "0,1–4,0 mm · pasos de 0,1 mm",
                ),
                Reading::localized(
                    "Mechanical keys",
                    "Teclas mecánicas",
                    "23 linear switches · 45 gf · 2 mm actuation · 4 mm travel",
                    "23 interruptores lineales · 45 gf · actuación a 2 mm · recorrido de 4 mm",
                ),
                Reading::localized(
                    "Rated switch life",
                    "Duración anunciada de los interruptores",
                    "MGX: 150 million presses · MLX: 80 million presses",
                    "MGX: 150 millones de pulsaciones · MLX: 80 millones de pulsaciones",
                ),
                Reading::new("USB polling maximum", "Sondeo USB máximo", "8000 Hz"),
                Reading::localized(
                    "Onboard memory",
                    "Memoria integrada",
                    "1 MB · up to 5 profiles · up to 20 lighting layers per profile",
                    "1 MB · hasta 5 perfiles · hasta 20 capas de iluminación por perfil",
                ),
                Reading::localized(
                    "Backlighting",
                    "Iluminación",
                    "Per-key RGB",
                    "RGB por tecla",
                ),
                Reading::localized(
                    "Actuation features",
                    "Funciones de actuación",
                    "Rapid Trigger · dual actuation · FlashTap",
                    "Rapid Trigger · doble actuación · FlashTap",
                ),
                Reading::localized(
                    "Key rollover",
                    "Pulsaciones simultáneas",
                    "Full NKRO · anti-ghosting",
                    "NKRO completo · antighosting",
                ),
                Reading::localized(
                    "USB cable",
                    "Cable USB",
                    "Detachable USB-C to USB-A · 1.8 m",
                    "USB-C a USB-A desmontable · 1,8 m",
                ),
                Reading::localized(
                    "Chassis",
                    "Chasis",
                    "Aluminium top plate · silicone dampening · magnetic palm rest",
                    "Placa superior de aluminio · amortiguación de silicona · reposamuñecas magnético",
                ),
                Reading::new(
                    "Compatible platforms",
                    "Plataformas compatibles",
                    "PC · Mac · Xbox One / Series X|S · PlayStation 4 / 5",
                ),
                Reading::new("Size", "Dimensiones", "366 × 135 × 39.8 mm"),
                Reading::localized("Weight", "Peso", "967.14 g", "967,14 g"),
            ],
            language.text(
                "https://www.corsair.com/us/en/explorer/gamer/keyboards/k70-pro-tkl/",
                "https://www.corsair.com/es/es/explorer/gamer/keyboards/k70-pro-tkl/",
            ),
        ),
        HomeDevice::Mouse => mouse_specs(mouse),
        HomeDevice::Headset => (
            vec![
                Reading::localized(
                    "Hardware models",
                    "Modelos de hardware",
                    "A00186 headset · A00187 base",
                    "Auriculares A00186 · base A00187",
                ),
                Reading::new("Drivers", "Transductores", "PRO-G GRAPHENE · 40 mm"),
                Reading::localized("Ear cups", "Copas", "Open-back", "Abiertas"),
                Reading::new(
                    "Headphone frequency response",
                    "Respuesta de los auriculares",
                    "20 Hz – 20 kHz",
                ),
                Reading::localized(
                    "Wireless audio",
                    "Audio inalámbrico",
                    "24-bit / 48 kHz LIGHTSPEED · Bluetooth 5.0 + LE",
                    "LIGHTSPEED de 24 bits / 48 kHz · Bluetooth 5.0 + LE",
                ),
                Reading::new(
                    "Rated wireless range",
                    "Alcance inalámbrico anunciado",
                    "15 m",
                ),
                Reading::localized(
                    "Boom microphone",
                    "Micrófono de brazo",
                    "Omnidirectional · 60 Hz – 20 kHz · 16-bit / 48 kHz · flip to mute",
                    "Omnidireccional · 60 Hz – 20 kHz · 16 bits / 48 kHz · gira para silenciar",
                ),
                Reading::localized(
                    "USB Game output",
                    "Salida USB de juego",
                    "Stereo · 24-bit / 48 kHz",
                    "Estéreo · 24 bits / 48 kHz",
                ),
                Reading::localized(
                    "USB Voice output and StreamPort",
                    "Salida USB de voz y puerto de emisión",
                    "Stereo · 16-bit / 48 kHz",
                    "Estéreo · 16 bits / 48 kHz",
                ),
                Reading::localized(
                    "PLAYSYNC inputs on the base",
                    "Entradas PLAYSYNC de la base",
                    "PC (PC / Mac) · PS (PlayStation / Switch) · XBOX",
                    "PC (PC / Mac) · PS (PlayStation / Switch) · XBOX",
                ),
                Reading::localized(
                    "Base power",
                    "Alimentación de la base",
                    "Separate USB-C input · 5 V / 2 A power adapter",
                    "Entrada USB-C independiente · adaptador de 5 V / 2 A",
                ),
                Reading::localized(
                    "Rated battery life",
                    "Autonomía anunciada",
                    "Up to 24 h at 78 dB",
                    "Hasta 24 h a 78 dB",
                ),
                Reading::localized(
                    "Charging",
                    "Carga",
                    "Magnetic base or USB-C · about 3 h from empty",
                    "Base magnética o USB-C · unas 3 h desde batería vacía",
                ),
                Reading::localized(
                    "Audio features",
                    "Funciones de audio",
                    "Game / voice mix · parametric EQ · sidetone · stream mix",
                    "Mezcla juego / voz · ecualizador paramétrico · retorno de micrófono · mezcla de emisión",
                ),
                Reading::new(
                    "Platforms",
                    "Plataformas",
                    "PC · Mac · Xbox · PlayStation 4 / 5 · Nintendo Switch",
                ),
                Reading::localized(
                    "Headset dimensions (W × D × H)",
                    "Dimensiones de los auriculares (ancho × fondo × alto)",
                    "185.8 × 184.9 × 91.5 mm · 375 g",
                    "185,8 × 184,9 × 91,5 mm · 375 g",
                ),
                Reading::localized(
                    "Base dimensions (W × D × H)",
                    "Dimensiones de la base (ancho × fondo × alto)",
                    "123.4 × 147.7 × 40 mm · 305 g",
                    "123,4 × 147,7 × 40 mm · 305 g",
                ),
            ],
            "https://support.logi.com/hc/en-001/articles/23905995438231-Specification-Logitech-G-A50",
        ),
    }
}

fn mouse_specs(mouse: Option<Peripheral>) -> (Vec<Reading>, &'static str) {
    let mut readings = vec![
        Reading::new("Sensor", "Sensor", "HERO 2"),
        Reading::localized(
            "Switches",
            "Interruptores",
            "LIGHTFORCE optical-mechanical",
            "LIGHTFORCE óptico-mecánicos",
        ),
        Reading::new("Weight", "Peso", "60 g"),
        Reading::localized(
            "Rated battery life",
            "Autonomía anunciada",
            "Up to 95 h in continuous motion",
            "Hasta 95 h en movimiento continuo",
        ),
        Reading::localized(
            "Connection",
            "Conexión",
            "USB-A LIGHTSPEED receiver · 1.8 m USB-C charging and data cable",
            "Receptor LIGHTSPEED USB-A · cable USB-C de 1,8 m para carga y datos",
        ),
    ];
    let source = match mouse {
        Some(Peripheral::Superlight2Usb) => {
            readings.extend([
                Reading::localized(
                    "Hardware models",
                    "Modelos de hardware",
                    "MR0097 mouse · CU0025 receiver",
                    "Ratón MR0097 · receptor CU0025",
                ),
                Reading::localized(
                    "Rated USB speed",
                    "Velocidad USB anunciada",
                    "Full Speed by cable · High Speed at the receiver",
                    "Full Speed por cable · High Speed en el receptor",
                ),
                Reading::new(
                    "Sensitivity range",
                    "Rango de sensibilidad",
                    "100–44 000 DPI",
                ),
                Reading::new("Tracking speed", "Velocidad de seguimiento", ">888 IPS"),
                Reading::new(
                    "Tracking acceleration",
                    "Aceleración de seguimiento",
                    ">88 g",
                ),
                Reading::new(
                    "Wireless polling maximum",
                    "Sondeo inalámbrico máximo",
                    "8000 Hz",
                ),
                Reading::localized(
                    "Size",
                    "Dimensiones",
                    "125 × 63.5 × 40 mm",
                    "125 × 63,5 × 40 mm",
                ),
            ]);
            "https://support.logi.com/hc/en-001/articles/15235304069783-Specification-G-PRO-X-Superlight-2-Lightspeed-Gaming-Mouse"
        }
        Some(Peripheral::SuperlightDexUsb) => {
            readings.extend([
                Reading::localized(
                    "Hardware models",
                    "Modelos de hardware",
                    "MR0115 mouse · CU0025 receiver",
                    "Ratón MR0115 · receptor CU0025",
                ),
                Reading::localized(
                    "Shape",
                    "Forma",
                    "Right-handed asymmetrical",
                    "Asimétrica para diestros",
                ),
                Reading::localized(
                    "Size",
                    "Dimensiones",
                    "125.8 × 67.7 × 43.9 mm",
                    "125,8 × 67,7 × 43,9 mm",
                ),
            ]);
            "https://support.logi.com/hc/en-nz/articles/24668087532823-Specification-PRO-X-SUPERLIGHT-2-DEX"
        }
        _ => "https://www.logitechg.com/en-us/shop/p/pro-x2-superlight-wireless-mouse.910-006795",
    };
    (readings, source)
}
