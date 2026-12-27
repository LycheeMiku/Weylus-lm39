enum LogLevel {
    ERROR = 0,
    WARN,
    INFO,
    DEBUG,
    TRACE,
}

let log_pre: HTMLPreElement;
let log_level: LogLevel = LogLevel.ERROR;
let no_log_messages: boolean = true;
const MAX_LOG_LINES = 60;
const logLines: string[] = [];

function run(level: string) {
    window.onload = () => {
        log_pre = document.getElementById("log") as HTMLPreElement;
        logLines.length = 0;
        if (log_pre) log_pre.textContent = "";
        if (LogLevel[level] !== undefined) {
            log_level = LogLevel[level];
        }
        window.addEventListener("error", (e: ErrorEvent) => {
            if (e.error) {
                log(LogLevel.ERROR, `${e.filename}:L${e.lineno}:${e.colno}: ${e.message}`);
            }
            return false;
        }, true);
        init();
    };
}

function log(level: LogLevel, msg: string) {
    if (level > log_level) return;
    if (level === LogLevel.TRACE) console.trace(msg);
    else if (level === LogLevel.DEBUG) console.debug(msg);
    else if (level === LogLevel.INFO) console.info(msg);
    else if (level === LogLevel.WARN) console.warn(msg);
    else if (level === LogLevel.ERROR) console.error(msg);

    if (no_log_messages && log_pre) {
        no_log_messages = false;
        let logSec = document.getElementById("log_section");
        if (logSec) logSec.classList.remove("hide");
    }
    if (log_pre) {
        logLines.push(`${LogLevel[level]}: ${msg}`);
        if (logLines.length > MAX_LOG_LINES) {
            logLines.splice(0, logLines.length - MAX_LOG_LINES);
        }
        log_pre.textContent = logLines.join("\n") + "\n";
    }
}

class Settings {
    webSocket: WebSocket;
    capturable_select: HTMLSelectElement;
    stylus_only: HTMLInputElement;
    lock_aspect_ratio: HTMLInputElement;
    orientation_select: HTMLSelectElement;
    canvas_bg_select: HTMLSelectElement;
    hover_rate_select: HTMLSelectElement;
    contact_rate_select: HTMLSelectElement;
    hud_mode_select: HTMLSelectElement;
    stroke_preview: HTMLInputElement;
    preview_rate_select: HTMLSelectElement;
    eco_mode: HTMLInputElement;
    show_shortcut_bar: HTMLInputElement;
    pressure_curve_preset: HTMLSelectElement;
    pressure_sensitivity: HTMLInputElement;
    gamma_out: HTMLOutputElement;
    min_pressure: HTMLInputElement;
    stroke_smoothing_preset: HTMLSelectElement;
    stroke_smoothing: HTMLInputElement;
    stroke_smooth_out: HTMLOutputElement;
    anti_staircase: HTMLInputElement;
    rotation_sensitivity: HTMLInputElement;
    rotation_sens_out: HTMLOutputElement;
    tilt_sensitivity: HTMLInputElement;
    tilt_sens_out: HTMLOutputElement;
    angle_smoothing: HTMLInputElement;
    angle_smooth_out: HTMLOutputElement;
    debug_overlay_check: HTMLInputElement;
    settings_panel: HTMLElement;
    visible: boolean = true;

    // Cached primitive values for zero-DOM-overhead pointer hot path
    stylusOnly: boolean = true;
    lockAspectRatio: boolean = true;
    canvasBg: string = "dots";
    monitorRefreshHz: number = 60;
    hoverRateSetting: string = "auto";
    hoverRateHz: number = 60;
    hoverIntervalMs: number = 0;
    contactRateHz: number = 120;
    contactIntervalMs: number = 0;
    hudMode: string = "status";
    strokePreview: boolean = true;
    previewRateSetting: string = "24";
    previewRateHz: number = 24;
    ecoMode: boolean = false;
    shortcutBarEnabled: boolean = true;
    shortcutBarCollapsed: boolean = false;
    minPressure: number = 0;
    gamma: number = 1.0;
    strokeSmoothing: number = 0.45;
    antiStaircase: boolean = true;
    rotationSensitivity: number = 0.35;
    tiltSensitivity: number = 0.5;
    angleSmoothing: number = 0.5;
    debugOverlay: boolean = false;

    constructor(webSocket: WebSocket) {
        this.webSocket = webSocket;
        this.capturable_select = document.getElementById("window") as HTMLSelectElement;
        this.stylus_only = document.getElementById("stylus_only") as HTMLInputElement;
        this.lock_aspect_ratio = document.getElementById("lock_aspect_ratio") as HTMLInputElement;
        this.orientation_select = document.getElementById("orientation") as HTMLSelectElement;
        this.canvas_bg_select = document.getElementById("canvas_bg") as HTMLSelectElement;
        this.hover_rate_select = document.getElementById("hover_rate") as HTMLSelectElement;
        this.contact_rate_select = document.getElementById("contact_rate") as HTMLSelectElement;
        this.hud_mode_select = document.getElementById("hud_mode") as HTMLSelectElement;
        this.stroke_preview = document.getElementById("stroke_preview") as HTMLInputElement;
        this.preview_rate_select = document.getElementById("preview_rate") as HTMLSelectElement;
        this.eco_mode = document.getElementById("eco_mode") as HTMLInputElement;
        this.show_shortcut_bar = document.getElementById("show_shortcut_bar") as HTMLInputElement;
        this.pressure_curve_preset = document.getElementById("pressure_curve_preset") as HTMLSelectElement;
        this.pressure_sensitivity = document.getElementById("pressure_sensitivity") as HTMLInputElement;
        this.gamma_out = document.getElementById("gamma_out") as HTMLOutputElement;
        this.min_pressure = document.getElementById("min_pressure") as HTMLInputElement;
        this.stroke_smoothing_preset = document.getElementById("stroke_smoothing_preset") as HTMLSelectElement;
        this.stroke_smoothing = document.getElementById("stroke_smoothing") as HTMLInputElement;
        this.stroke_smooth_out = document.getElementById("stroke_smooth_out") as HTMLOutputElement;
        this.anti_staircase = document.getElementById("anti_staircase") as HTMLInputElement;
        this.rotation_sensitivity = document.getElementById("rotation_sensitivity") as HTMLInputElement;
        this.rotation_sens_out = document.getElementById("rotation_sens_out") as HTMLOutputElement;
        this.tilt_sensitivity = document.getElementById("tilt_sensitivity") as HTMLInputElement;
        this.tilt_sens_out = document.getElementById("tilt_sens_out") as HTMLOutputElement;
        this.angle_smoothing = document.getElementById("angle_smoothing") as HTMLInputElement;
        this.angle_smooth_out = document.getElementById("angle_smooth_out") as HTMLOutputElement;
        this.debug_overlay_check = document.getElementById("enable_debug_overlay") as HTMLInputElement;
        this.settings_panel = document.getElementById("settings");

        let btn_toggle = document.getElementById("btn_toggle_sidebar");
        if (btn_toggle) {
            btn_toggle.onclick = () => this.toggle();
        }

        let btn_close = document.getElementById("btn_close_sidebar");
        if (btn_close) {
            btn_close.onclick = () => this.toggle();
        }

        let lefty = document.getElementById("lefty") as HTMLInputElement;
        if (lefty) {
            lefty.onchange = () => {
                document.body.classList.toggle("lefty", lefty.checked);
                this.save_settings();
                if (tabletEngine) tabletEngine.resize();
            };
        }

        let fullscreen = document.getElementById("fullscreen");
        if (fullscreen) {
            fullscreen.onclick = () => {
                if (!document.fullscreenElement) {
                    document.documentElement.requestFullscreen().catch(() => {});
                } else {
                    document.exitFullscreen().catch(() => {});
                }
            };
        }

        let refresh = document.getElementById("refresh");
        if (refresh) {
            refresh.onclick = () => this.webSocket.send('"GetCapturableList"');
        }

        let btn_cycle = document.getElementById("btn_cycle_monitor");
        if (btn_cycle) {
            btn_cycle.onclick = () => {
                let len = this.capturable_select.options.length;
                if (len > 1) {
                    this.capturable_select.selectedIndex = (this.capturable_select.selectedIndex + 1) % len;
                    this.save_and_sync();
                }
            };
        }

        let debug_check = this.debug_overlay_check;
        if (debug_check) {
            debug_check.onchange = () => {
                let dbg = document.getElementById("debug_overlay");
                if (dbg) {
                    dbg.classList.toggle("hide", !debug_check.checked);
                    if (debug_check.checked) {
                        dbg.textContent = `Wake: ${screenWakeLock.getStatusLabel()}`;
                    }
                }
                this.refreshCache();
                this.save_settings();
            };
        }

        const formatPct = (val: number) => `${Math.round(val * 100)}%`;

        if (this.rotation_sensitivity) {
            this.rotation_sensitivity.oninput = () => {
                if (this.rotation_sens_out) {
                    this.rotation_sens_out.value = formatPct(this.rotation_sensitivity.valueAsNumber || 0);
                }
                this.refreshCache();
            };
            this.rotation_sensitivity.onchange = () => {
                this.refreshCache();
                this.save_settings();
            };
        }

        if (this.tilt_sensitivity) {
            this.tilt_sensitivity.oninput = () => {
                if (this.tilt_sens_out) {
                    this.tilt_sens_out.value = formatPct(this.tilt_sensitivity.valueAsNumber || 0);
                }
                this.refreshCache();
            };
            this.tilt_sensitivity.onchange = () => {
                this.refreshCache();
                this.save_settings();
            };
        }

        if (this.angle_smoothing) {
            this.angle_smoothing.oninput = () => {
                if (this.angle_smooth_out) {
                    this.angle_smooth_out.value = formatPct(this.angle_smoothing.valueAsNumber || 0);
                }
                this.refreshCache();
            };
            this.angle_smoothing.onchange = () => {
                this.refreshCache();
                this.save_settings();
            };
        }

        if (this.stroke_smoothing) {
            this.stroke_smoothing.oninput = () => {
                if (this.stroke_smooth_out) {
                    this.stroke_smooth_out.value = formatPct(this.stroke_smoothing.valueAsNumber || 0);
                }
                if (this.stroke_smoothing_preset) {
                    this.stroke_smoothing_preset.value = "custom";
                }
                this.refreshCache();
            };
            this.stroke_smoothing.onchange = () => {
                this.save_and_sync();
            };
        }

        if (this.stroke_smoothing_preset) {
            this.stroke_smoothing_preset.onchange = () => {
                let val = this.stroke_smoothing_preset.value;
                if (val === "off") {
                    if (this.stroke_smoothing) this.stroke_smoothing.value = "0";
                } else if (val === "light") {
                    if (this.stroke_smoothing) this.stroke_smoothing.value = "0.25";
                } else if (val === "balanced") {
                    if (this.stroke_smoothing) this.stroke_smoothing.value = "0.45";
                } else if (val === "strong") {
                    if (this.stroke_smoothing) this.stroke_smoothing.value = "0.75";
                }
                if (this.stroke_smooth_out && this.stroke_smoothing) {
                    this.stroke_smooth_out.value = formatPct(this.stroke_smoothing.valueAsNumber || 0);
                }
                this.save_and_sync();
            };
        }

        if (this.anti_staircase) {
            this.anti_staircase.onchange = () => {
                this.save_and_sync();
            };
        }

        this.pressure_sensitivity.oninput = () => {
            this.gamma_out.value = this.pressure_sensitivity.value;
            this.pressure_curve_preset.value = "custom";
            this.refreshCache();
        };

        this.pressure_curve_preset.onchange = () => {
            let val = this.pressure_curve_preset.value;
            if (val === "linear") {
                this.pressure_sensitivity.value = "1.0";
            } else if (val === "soft") {
                this.pressure_sensitivity.value = "1.8";
            } else if (val === "hard") {
                this.pressure_sensitivity.value = "0.55";
            }
            this.gamma_out.value = this.pressure_sensitivity.value;
            this.refreshCache();
            this.save_settings();
        };

        let auto_sync = () => this.save_and_sync();
        let save_local = () => {
            this.refreshCache();
            this.save_settings();
        };
        this.capturable_select.onchange = auto_sync;
        this.stylus_only.onchange = auto_sync;
        this.orientation_select.onchange = auto_sync;
        this.lock_aspect_ratio.onchange = () => {
            this.refreshCache();
            this.save_settings();
            if (tabletEngine) tabletEngine.updateVisuals();
        };
        this.canvas_bg_select.onchange = save_local;
        if (this.hover_rate_select) {
            this.hover_rate_select.onchange = save_local;
        }
        if (this.contact_rate_select) {
            this.contact_rate_select.onchange = save_local;
        }
        if (this.hud_mode_select) {
            this.hud_mode_select.onchange = save_local;
        }
        this.stroke_preview.onchange = () => {
            this.refreshCache();
            this.save_settings();
            if (tabletEngine) tabletEngine.syncPreviewState();
        };
        if (this.preview_rate_select) {
            this.preview_rate_select.onchange = save_local;
        }
        if (this.eco_mode) {
            this.eco_mode.onchange = () => {
                this.refreshCache();
                if (this.ecoMode && this.visible) {
                    this.setSidebarVisible(false, false);
                }
                this.save_settings();
                if (tabletEngine) {
                    tabletEngine.syncPreviewState();
                    tabletEngine.updateVisuals();
                }
            };
        }
        if (this.show_shortcut_bar) {
            this.show_shortcut_bar.onchange = () => {
                this.refreshCache();
                this.save_settings();
            };
        }
        let btn_open_sc_modal = document.getElementById("btn_open_shortcut_modal");
        if (btn_open_sc_modal) {
            btn_open_sc_modal.onclick = () => {
                if (shortcutManager) shortcutManager.openModal();
            };
        }
        this.pressure_sensitivity.onchange = save_local;
        this.min_pressure.onchange = save_local;

        this.load_settings();
        this.refreshCache();
    }

    updateAutoRateOptionLabel(select: HTMLSelectElement | null) {
        if (!select || !select.options) return;
        for (let i = 0; i < select.options.length; i++) {
            if (select.options[i].value === "auto") {
                select.options[i].text = `Match Monitor (${this.monitorRefreshHz} Hz)`;
                break;
            }
        }
    }

    refreshCache() {
        this.stylusOnly = this.stylus_only ? this.stylus_only.checked : true;
        this.lockAspectRatio = this.lock_aspect_ratio ? this.lock_aspect_ratio.checked : true;
        this.canvasBg = this.canvas_bg_select ? this.canvas_bg_select.value : "dots";
        this.hoverRateSetting = this.hover_rate_select ? (this.hover_rate_select.value || "auto") : "auto";
        this.hoverRateHz = this.hoverRateSetting === "auto"
            ? this.monitorRefreshHz
            : (Number(this.hoverRateSetting) || 0);
        this.hoverIntervalMs = this.hoverRateHz > 0 ? (1000.0 / this.hoverRateHz) * 0.75 : 0;
        this.contactRateHz = this.contact_rate_select ? (Number(this.contact_rate_select.value) || 0) : 120;
        this.contactIntervalMs = this.contactRateHz > 0 ? (1000.0 / this.contactRateHz) * 0.85 : 0;
        this.hudMode = this.hud_mode_select ? (this.hud_mode_select.value || "status") : "status";
        this.strokePreview = this.stroke_preview ? this.stroke_preview.checked : true;
        this.previewRateSetting = this.preview_rate_select ? (this.preview_rate_select.value || "24") : "24";
        this.previewRateHz = this.previewRateSetting === "auto"
            ? this.monitorRefreshHz
            : (Number(this.previewRateSetting) || 24);
        this.ecoMode = this.eco_mode ? this.eco_mode.checked : false;
        this.shortcutBarEnabled = this.show_shortcut_bar ? this.show_shortcut_bar.checked : true;

        this.updateAutoRateOptionLabel(this.hover_rate_select);
        this.updateAutoRateOptionLabel(this.preview_rate_select);
        if (this.preview_rate_select) {
            this.preview_rate_select.disabled = !this.strokePreview || this.ecoMode;
        }
        if (tabletEngine) {
            tabletEngine.setPreviewRate(this.previewRateHz);
        }
        this.minPressure = this.min_pressure ? (this.min_pressure.valueAsNumber || 0) : 0;
        this.gamma = this.pressure_sensitivity ? (this.pressure_sensitivity.valueAsNumber || 1.0) : 1.0;
        this.strokeSmoothing = this.stroke_smoothing
            ? (isNaN(this.stroke_smoothing.valueAsNumber) ? 0.45 : this.stroke_smoothing.valueAsNumber)
            : 0.45;
        this.antiStaircase = this.anti_staircase ? this.anti_staircase.checked : true;
        this.rotationSensitivity = this.rotation_sensitivity
            ? (isNaN(this.rotation_sensitivity.valueAsNumber) ? 0.35 : this.rotation_sensitivity.valueAsNumber)
            : 0.35;
        this.tiltSensitivity = this.tilt_sensitivity
            ? (isNaN(this.tilt_sensitivity.valueAsNumber) ? 0.5 : this.tilt_sensitivity.valueAsNumber)
            : 0.5;
        this.angleSmoothing = this.angle_smoothing
            ? (isNaN(this.angle_smoothing.valueAsNumber) ? 0.5 : this.angle_smoothing.valueAsNumber)
            : 0.5;
        this.debugOverlay = this.debug_overlay_check ? this.debug_overlay_check.checked : false;

        if (this.rotation_sens_out) {
            this.rotation_sens_out.value = `${Math.round(this.rotationSensitivity * 100)}%`;
        }
        if (this.tilt_sens_out) {
            this.tilt_sens_out.value = `${Math.round(this.tiltSensitivity * 100)}%`;
        }
        if (this.angle_smooth_out) {
            this.angle_smooth_out.value = `${Math.round(this.angleSmoothing * 100)}%`;
        }
        if (this.stroke_smooth_out) {
            this.stroke_smooth_out.value = `${Math.round(this.strokeSmoothing * 100)}%`;
        }

        document.body.classList.toggle("eco-mode", this.ecoMode);
        document.body.dataset.bg = this.canvasBg;
        let isOledBg = this.canvasBg === "oled" || this.canvasBg === "oled_dots" || this.canvasBg === "oled_grid";
        document.body.classList.toggle("oled-bg", isOledBg);

        if (hudOverlay) {
            hudOverlay.syncVisibility();
        }
        if (shortcutManager) {
            shortcutManager.syncDockState();
        }
    }

    isStrokePreviewActive(): boolean {
        return this.strokePreview && !this.ecoMode;
    }

    getEffectiveHudMode(): string {
        if (this.ecoMode) return "off";
        return this.hudMode;
    }

    isHudActive(): boolean {
        return !this.ecoMode && this.hudMode !== "off";
    }

    setSidebarVisible(vis: boolean, save: boolean) {
        this.visible = vis;
        this.settings_panel.classList.toggle("hide", !this.visible);
        let btn_toggle = document.getElementById("btn_toggle_sidebar");
        if (btn_toggle) {
            btn_toggle.style.display = this.visible ? "none" : "flex";
        }
        if (save) {
            this.save_settings();
        }
        if (tabletEngine) {
            tabletEngine.resize();
        }
    }

    toggle() {
        this.setSidebarVisible(!this.visible, true);
    }

    save_and_sync() {
        this.updateTargetMonitorAspect();
        this.refreshCache();
        this.save_settings();
        this.send_server_config();
        if (tabletEngine) {
            tabletEngine.syncPreviewState();
            tabletEngine.updateVisuals();
        }
    }

    updateTargetMonitorAspect() {
        let opt = this.capturable_select.options[this.capturable_select.selectedIndex];
        if (opt) {
            let m = opt.text.match(/(\d+)x(\d+)/);
            if (m && tabletEngine) {
                let w = parseInt(m[1], 10);
                let h = parseInt(m[2], 10);
                if (w > 0 && h > 0) {
                    tabletEngine.targetAspectRatio = w / h;
                    tabletEngine.updateVisuals();
                }
            }
            let hzMatch = opt.text.match(/@\s*(\d+(?:\.\d+)?)\s*Hz/i);
            let parsedHz = hzMatch ? Math.round(parseFloat(hzMatch[1])) : 60;
            this.monitorRefreshHz = Math.max(15, Math.min(500, parsedHz || 60));
            this.refreshCache();
            if (pointerHandler && pointerHandler.hud) {
                pointerHandler.hud.setMonitor(opt.text);
            }
        }
    }

    send_server_config() {
        let conf = {
            capturable_id: Number(this.capturable_select.value) || 0,
            tablet_mode: true,
            stylus_only: this.stylusOnly,
            lock_aspect_ratio: this.lockAspectRatio,
            orientation: Number(this.orientation_select.value) || 0,
            pressure_curve: this.pressure_curve_preset.value,
            pressure_sensitivity: this.gamma,
            stroke_smoothing: this.strokeSmoothing,
            anti_staircase: this.antiStaircase,
        };
        if (this.webSocket.readyState === WebSocket.OPEN) {
            this.webSocket.send(JSON.stringify({ Config: conf }));
        }
    }

    save_settings() {
        let data = {
            capturable_id: this.capturable_select.value,
            stylus_only: this.stylus_only.checked,
            lock_aspect_ratio: this.lock_aspect_ratio.checked,
            orientation: this.orientation_select.value,
            canvas_bg: this.canvas_bg_select.value,
            hover_rate: this.hover_rate_select ? this.hover_rate_select.value : "auto",
            hover_rate_v2: true,
            contact_rate: this.contact_rate_select ? this.contact_rate_select.value : "120",
            contact_rate_v2: true,
            hud_mode: this.hud_mode_select ? this.hud_mode_select.value : "status",
            stroke_preview: this.stroke_preview.checked,
            preview_rate: this.preview_rate_select ? this.preview_rate_select.value : "24",
            eco_mode: this.eco_mode ? this.eco_mode.checked : false,
            shortcut_bar_enabled: this.show_shortcut_bar ? this.show_shortcut_bar.checked : true,
            shortcut_bar_collapsed: this.shortcutBarCollapsed,
            sidebar_visible: this.visible,
            pressure_curve_preset: this.pressure_curve_preset.value,
            pressure_sensitivity: this.pressure_sensitivity.value,
            min_pressure: this.min_pressure.value,
            stroke_smoothing_preset: this.stroke_smoothing_preset ? this.stroke_smoothing_preset.value : "balanced",
            stroke_smoothing: this.stroke_smoothing ? this.stroke_smoothing.value : "0.45",
            anti_staircase: this.anti_staircase ? this.anti_staircase.checked : true,
            rotation_sensitivity: this.rotation_sensitivity ? this.rotation_sensitivity.value : "0.35",
            tilt_sensitivity: this.tilt_sensitivity ? this.tilt_sensitivity.value : "0.5",
            angle_smoothing: this.angle_smoothing ? this.angle_smoothing.value : "0.5",
            lefty: (document.getElementById("lefty") as HTMLInputElement)?.checked || false,
        };
        localStorage.setItem("weylus_tablet_settings", JSON.stringify(data));
        localStorage.setItem("weylus_saved_capturable_id", this.capturable_select.value);
    }

    load_settings() {
        let s = localStorage.getItem("weylus_tablet_settings");
        if (!s) return;
        try {
            let data = JSON.parse(s);
            if (data.lefty !== undefined) {
                let lefty = document.getElementById("lefty") as HTMLInputElement;
                if (lefty) {
                    lefty.checked = data.lefty;
                    document.body.classList.toggle("lefty", data.lefty);
                }
            }
            if (data.stylus_only !== undefined) this.stylus_only.checked = data.stylus_only;
            if (data.lock_aspect_ratio !== undefined) this.lock_aspect_ratio.checked = data.lock_aspect_ratio;
            if (data.orientation !== undefined) this.orientation_select.value = data.orientation;
            if (data.canvas_bg !== undefined) this.canvas_bg_select.value = data.canvas_bg;
            if (this.hover_rate_select) {
                if (data.hover_rate !== undefined) {
                    let hr = String(data.hover_rate);
                    // One-time migration from legacy default "0" (Native Full) to new default "auto" (Match Monitor)
                    if (hr === "0" && !data.hover_rate_v2) {
                        hr = "auto";
                    }
                    this.hover_rate_select.value = hr;
                } else {
                    this.hover_rate_select.value = "auto";
                }
            }
            if (this.contact_rate_select) {
                if (data.contact_rate !== undefined) {
                    let cr = String(data.contact_rate);
                    // One-time migration from legacy default "0" (240 Hz) to "120" (matches backend ceiling)
                    if (cr === "0" && !data.contact_rate_v2) {
                        cr = "120";
                    }
                    this.contact_rate_select.value = cr;
                } else {
                    this.contact_rate_select.value = "120";
                }
            }
            if (this.hud_mode_select) {
                if (data.hud_mode !== undefined) {
                    this.hud_mode_select.value = String(data.hud_mode);
                } else if (data.enable_hud === false) {
                    this.hud_mode_select.value = "off";
                } else {
                    this.hud_mode_select.value = "status";
                }
            }
            if (data.stroke_preview !== undefined) this.stroke_preview.checked = data.stroke_preview;
            if (this.preview_rate_select) {
                this.preview_rate_select.value = data.preview_rate !== undefined ? String(data.preview_rate) : "24";
            }
            if (data.eco_mode !== undefined && this.eco_mode) this.eco_mode.checked = data.eco_mode;
            if (data.shortcut_bar_enabled !== undefined && this.show_shortcut_bar) {
                this.show_shortcut_bar.checked = !!data.shortcut_bar_enabled;
            }
            if (data.shortcut_bar_collapsed !== undefined) {
                this.shortcutBarCollapsed = !!data.shortcut_bar_collapsed;
            }
            if (data.sidebar_visible !== undefined) {
                this.setSidebarVisible(!!data.sidebar_visible, false);
            }
            if (data.pressure_curve_preset !== undefined) this.pressure_curve_preset.value = data.pressure_curve_preset;
            if (data.pressure_sensitivity !== undefined) {
                this.pressure_sensitivity.value = data.pressure_sensitivity;
                this.gamma_out.value = data.pressure_sensitivity;
            }
            if (data.min_pressure !== undefined) this.min_pressure.value = data.min_pressure;
            if (data.stroke_smoothing_preset !== undefined && this.stroke_smoothing_preset) {
                this.stroke_smoothing_preset.value = data.stroke_smoothing_preset;
            }
            if (data.stroke_smoothing !== undefined && this.stroke_smoothing) {
                this.stroke_smoothing.value = data.stroke_smoothing;
                if (this.stroke_smooth_out) {
                    this.stroke_smooth_out.value = `${Math.round((Number(data.stroke_smoothing) || 0) * 100)}%`;
                }
            }
            if (data.anti_staircase !== undefined && this.anti_staircase) {
                this.anti_staircase.checked = !!data.anti_staircase;
            }
            if (data.rotation_sensitivity !== undefined && this.rotation_sensitivity) {
                this.rotation_sensitivity.value = data.rotation_sensitivity;
            }
            if (data.tilt_sensitivity !== undefined && this.tilt_sensitivity) {
                this.tilt_sensitivity.value = data.tilt_sensitivity;
            }
            if (data.angle_smoothing !== undefined && this.angle_smoothing) {
                this.angle_smoothing.value = data.angle_smoothing;
            }
        } catch (_) {}
    }
}

interface StrokePoint {
    x: number;
    y: number;
    pressure: number;
    time: number;
    eraser: boolean;
}

const STROKE_COLORS: string[] = [];
const ERASER_STROKE_COLORS: string[] = [];
for (let i = 0; i <= 16; i++) {
    STROKE_COLORS.push(`rgba(59, 130, 246, ${i / 16})`);
    ERASER_STROKE_COLORS.push(`rgba(239, 68, 68, ${i / 16})`);
}

const PCT_STRINGS: string[] = [];
for (let i = 0; i <= 100; i++) {
    PCT_STRINGS.push(`${i}%`);
}

class TabletEngine {
    canvas: HTMLCanvasElement;
    ctx: CanvasRenderingContext2D;
    mainEl: HTMLElement | null;
    activeAreaEl: HTMLElement | null;
    toggleBtn: HTMLElement | null;
    animating: boolean = false;
    lastRenderMs: number = 0;
    cssW: number = 1;
    cssH: number = 1;
    cachedRect: DOMRect | null = null;
    // Active area stored in CSS pixels for direct pointer normalization & 1x preview drawing
    activeRect: { x: number; y: number; w: number; h: number } = { x: 0, y: 0, w: 1, h: 1 };
    lastBoxX: number = -1;
    lastBoxY: number = -1;
    lastBoxW: number = -1;
    lastBoxH: number = -1;
    lastHasLetterbox: boolean = false;
    targetAspectRatio: number = 16 / 9;
    strokes: StrokePoint[][] = [];
    currentStrokes: Map<number, StrokePoint[]> = new Map();
    strokePool: StrokePoint[][] = [];
    pointPool: StrokePoint[] = [];
    hasPrevDirty: boolean = false;
    prevDirtyMinX: number = 0;
    prevDirtyMinY: number = 0;
    prevDirtyMaxX: number = 0;
    prevDirtyMaxY: number = 0;
    hasCurDirty: boolean = false;
    curDirtyMinX: number = 0;
    curDirtyMinY: number = 0;
    curDirtyMaxX: number = 0;
    curDirtyMaxY: number = 0;
    fadeDuration: number = 800; // ms
    frameIntervalMs: number = 37.5; // Default 24fps cap ((1000/24)*0.9) to save ProMotion/GPU power
    previewTimer: any = null;
    boundRenderLoop: () => void;
    boundScheduleRaf: () => void;

    constructor(canvas: HTMLCanvasElement) {
        this.canvas = canvas;
        this.ctx = canvas.getContext("2d");
        this.mainEl = document.getElementById("main");
        this.activeAreaEl = document.getElementById("active_area");
        this.toggleBtn = document.getElementById("btn_toggle_sidebar");
        this.boundRenderLoop = () => this.renderLoop();
        this.boundScheduleRaf = () => {
            this.previewTimer = null;
            this.requestRenderImmediate();
        };
        if (settings) {
            this.setPreviewRate(settings.previewRateHz);
        }
        this.resize();
        window.addEventListener("resize", () => {
            this.resize();
        });
    }

    clearPreviewTimer() {
        if (this.previewTimer !== null) {
            clearTimeout(this.previewTimer);
            this.previewTimer = null;
        }
    }

    setPreviewRate(hz: number) {
        let clamped = Math.max(15, Math.min(500, hz || 24));
        this.frameIntervalMs = (1000.0 / clamped) * 0.9;
        this.clearPreviewTimer();
        if (this.strokes.length > 0 || this.currentStrokes.size > 0) {
            this.requestRenderImmediate();
        }
    }

    getCanvasRect(): DOMRect {
        if (!this.cachedRect || this.cachedRect.width === 0 || this.cachedRect.height === 0) {
            this.cachedRect = this.canvas.getBoundingClientRect();
        }
        return this.cachedRect;
    }

    recycleStroke(stroke: StrokePoint[]) {
        for (let i = 0; i < stroke.length; i++) {
            if (this.pointPool.length < 256) {
                this.pointPool.push(stroke[i]);
            }
        }
        stroke.length = 0;
        if (this.strokePool.length < 16) {
            this.strokePool.push(stroke);
        }
    }

    syncPreviewState() {
        let previewOn = settings ? settings.isStrokePreviewActive() : true;
        if (!previewOn) {
            this.clearPreviewTimer();
            this.lastRenderMs = 0;
            for (let i = 0; i < this.strokes.length; i++) {
                this.recycleStroke(this.strokes[i]);
            }
            this.strokes.length = 0;
            this.currentStrokes.forEach((s) => this.recycleStroke(s));
            this.currentStrokes.clear();
            this.hasPrevDirty = false;
            if (this.canvas.width !== 1 || this.canvas.height !== 1) {
                this.canvas.width = 1;
                this.canvas.height = 1;
            }
        } else {
            if (this.canvas.width !== this.cssW || this.canvas.height !== this.cssH) {
                this.canvas.width = this.cssW;
                this.canvas.height = this.cssH;
                this.hasPrevDirty = false;
            }
        }
    }

    resize() {
        let rect = this.canvas.getBoundingClientRect();
        this.cachedRect = rect;
        this.cssW = Math.max(1, Math.round(rect.width));
        this.cssH = Math.max(1, Math.round(rect.height));

        // Preview layer runs at 1x CSS resolution (75% less memory/fillrate) or 1x1 when off
        this.syncPreviewState();
        this.calculateActiveArea();
    }

    calculateActiveArea() {
        let cw = this.cssW;
        let ch = this.cssH;
        let isLocked = settings ? settings.lockAspectRatio : true;
        if (!isLocked) {
            this.activeRect.x = 0;
            this.activeRect.y = 0;
            this.activeRect.w = cw;
            this.activeRect.h = ch;
        } else {
            let tabletAR = cw / ch;
            let targetAR = this.targetAspectRatio;
            let aw = cw;
            let ah = ch;
            if (tabletAR > targetAR) {
                aw = Math.round(ch * targetAR);
            } else {
                ah = Math.round(cw / targetAR);
            }
            this.activeRect.x = Math.round((cw - aw) / 2);
            this.activeRect.y = Math.round((ch - ah) / 2);
            this.activeRect.w = aw;
            this.activeRect.h = ah;
        }

        let ar = this.activeRect;
        let hasLetterbox = isLocked && (ar.w < cw || ar.h < ch);
        if (this.activeAreaEl) {
            if (ar.x !== this.lastBoxX || ar.y !== this.lastBoxY || ar.w !== this.lastBoxW || ar.h !== this.lastBoxH) {
                this.lastBoxX = ar.x;
                this.lastBoxY = ar.y;
                this.lastBoxW = ar.w;
                this.lastBoxH = ar.h;
                let s = this.activeAreaEl.style;
                s.left = `${ar.x}px`;
                s.top = `${ar.y}px`;
                s.width = `${ar.w}px`;
                s.height = `${ar.h}px`;
            }
            if (hasLetterbox !== this.lastHasLetterbox) {
                this.lastHasLetterbox = hasLetterbox;
                this.activeAreaEl.classList.toggle("has-border", hasLetterbox);
                if (this.mainEl) {
                    this.mainEl.classList.toggle("has-letterbox", hasLetterbox);
                }
            }
        }

        // Dock settings button to vertical mid-edge when there is no top letterbox margin
        // so it never blocks Windows' top-right window close/min/max controls.
        if (this.toggleBtn) {
            this.toggleBtn.classList.toggle("dock-edge", this.activeRect.y < 40);
        }
    }

    updateVisuals() {
        this.calculateActiveArea();
    }

    requestRenderImmediate() {
        if (!this.animating) {
            this.animating = true;
            requestAnimationFrame(this.boundRenderLoop);
        }
    }

    requestRender() {
        if (this.animating || this.previewTimer !== null) {
            return;
        }
        if (this.lastRenderMs > 0 && this.frameIntervalMs >= 20) {
            let remaining = this.frameIntervalMs - (performance.now() - this.lastRenderMs);
            if (remaining > 4) {
                this.previewTimer = setTimeout(this.boundScheduleRaf, Math.max(1, Math.floor(remaining - 4)));
                return;
            }
        }
        this.requestRenderImmediate();
    }

    addPoint(pointerId: number, cssX: number, cssY: number, pressure: number, timeMs: number, isEraser: boolean = false) {
        if (!settings || !settings.isStrokePreviewActive()) return;
        let stroke = this.currentStrokes.get(pointerId);
        if (!stroke) {
            stroke = this.strokePool.length > 0 ? this.strokePool.pop() : [];
            this.currentStrokes.set(pointerId, stroke);
        } else if (stroke.length > 0) {
            // Spatial decimation (<3px) for local preview only; network keeps full 240Hz
            let prev = stroke[stroke.length - 1];
            if (Math.abs(cssX - prev.x) + Math.abs(cssY - prev.y) < 3) {
                return;
            }
        }
        let pt: StrokePoint;
        if (this.pointPool.length > 0) {
            pt = this.pointPool.pop();
            pt.x = cssX;
            pt.y = cssY;
            pt.pressure = pressure;
            pt.time = timeMs;
            pt.eraser = isEraser;
        } else {
            pt = { x: cssX, y: cssY, pressure, time: timeMs, eraser: isEraser };
        }
        stroke.push(pt);
        this.requestRender();
    }

    endStroke(pointerId: number) {
        let stroke = this.currentStrokes.get(pointerId);
        if (stroke) {
            if (stroke.length > 0) {
                this.strokes.push(stroke);
                this.requestRender();
            } else {
                this.recycleStroke(stroke);
            }
            this.currentStrokes.delete(pointerId);
        }
    }

    expandCurDirty(x: number, y: number) {
        if (!this.hasCurDirty) {
            this.hasCurDirty = true;
            this.curDirtyMinX = x;
            this.curDirtyMinY = y;
            this.curDirtyMaxX = x;
            this.curDirtyMaxY = y;
        } else {
            if (x < this.curDirtyMinX) this.curDirtyMinX = x;
            if (y < this.curDirtyMinY) this.curDirtyMinY = y;
            if (x > this.curDirtyMaxX) this.curDirtyMaxX = x;
            if (y > this.curDirtyMaxY) this.curDirtyMaxY = y;
        }
    }

    drawStroke(ctx: CanvasRenderingContext2D, stroke: StrokePoint[], now: number) {
        if (stroke.length < 2) return;
        let activeKey = -1;
        let pathOpen = false;
        let fadeDur = this.fadeDuration;

        for (let i = 1; i < stroke.length; i++) {
            let p0 = stroke[i - 1];
            let p1 = stroke[i];
            let age = now - p1.time;
            let alpha = 1.0 - (age / fadeDur);
            if (alpha <= 0) {
                if (pathOpen) {
                    ctx.stroke();
                    pathOpen = false;
                    activeKey = -1;
                }
                continue;
            }

            this.expandCurDirty(p0.x, p0.y);
            this.expandCurDirty(p1.x, p1.y);

            let alphaIdx = Math.max(1, Math.min(16, Math.round(alpha * 16)));
            let avgPressure = (p0.pressure + p1.pressure) * 0.5;
            let widthIdx = Math.round(Math.max(1.5, avgPressure * 8) * 2);
            let eraserBit = (p0.eraser || p1.eraser) ? 1 : 0;
            let key = (eraserBit << 16) | (alphaIdx << 8) | widthIdx;

            if (key !== activeKey) {
                if (pathOpen) {
                    ctx.stroke();
                }
                ctx.strokeStyle = eraserBit ? ERASER_STROKE_COLORS[alphaIdx] : STROKE_COLORS[alphaIdx];
                ctx.lineWidth = widthIdx * 0.5;
                ctx.beginPath();
                ctx.moveTo(p0.x, p0.y);
                pathOpen = true;
                activeKey = key;
            }
            ctx.lineTo(p1.x, p1.y);
        }
        if (pathOpen) {
            ctx.stroke();
        }
    }

    renderLoop() {
        this.animating = false;

        if (!settings || !settings.isStrokePreviewActive()) {
            this.syncPreviewState();
            return;
        }

        let now = performance.now();
        let hasActiveWork = this.strokes.length > 0 || this.currentStrokes.size > 0 || this.hasPrevDirty;
        if (!hasActiveWork) {
            return;
        }

        // Throttle preview animation to configured preview rate to save ProMotion & GPU battery
        if (this.lastRenderMs > 0 && now - this.lastRenderMs < this.frameIntervalMs) {
            let remaining = this.frameIntervalMs - (now - this.lastRenderMs);
            if (this.frameIntervalMs >= 20 && remaining > 4) {
                this.previewTimer = setTimeout(this.boundScheduleRaf, Math.max(1, Math.floor(remaining - 4)));
            } else {
                this.requestRenderImmediate();
            }
            return;
        }
        this.lastRenderMs = now;

        let ctx = this.ctx;
        let cw = this.canvas.width;
        let ch = this.canvas.height;

        // Dirty-rect partial clear instead of clearing full screen
        if (this.hasPrevDirty) {
            let pad = 14;
            let cx = Math.max(0, Math.floor(this.prevDirtyMinX - pad));
            let cy = Math.max(0, Math.floor(this.prevDirtyMinY - pad));
            let cx2 = Math.min(cw, Math.ceil(this.prevDirtyMaxX + pad));
            let cy2 = Math.min(ch, Math.ceil(this.prevDirtyMaxY + pad));
            if (cx2 > cx && cy2 > cy) {
                ctx.clearRect(cx, cy, cx2 - cx, cy2 - cy);
            }
        }

        // In-place compaction of expired strokes (zero array allocation)
        let writeIdx = 0;
        for (let i = 0; i < this.strokes.length; i++) {
            let s = this.strokes[i];
            let lastPt = s[s.length - 1];
            if (now - lastPt.time < this.fadeDuration) {
                this.strokes[writeIdx++] = s;
            } else {
                this.recycleStroke(s);
            }
        }
        this.strokes.length = writeIdx;

        this.hasCurDirty = false;

        if (this.strokes.length > 0 || this.currentStrokes.size > 0) {
            ctx.lineCap = "round";
            ctx.lineJoin = "round";

            for (let i = 0; i < this.strokes.length; i++) {
                this.drawStroke(ctx, this.strokes[i], now);
            }
            if (this.currentStrokes.size > 0) {
                this.currentStrokes.forEach((stroke) => {
                    this.drawStroke(ctx, stroke, now);
                });
            }
        }

        this.hasPrevDirty = this.hasCurDirty;
        this.prevDirtyMinX = this.curDirtyMinX;
        this.prevDirtyMinY = this.curDirtyMinY;
        this.prevDirtyMaxX = this.curDirtyMaxX;
        this.prevDirtyMaxY = this.curDirtyMaxY;

        if (this.strokes.length > 0 || this.currentStrokes.size > 0) {
            this.requestRender();
        } else {
            this.lastRenderMs = 0;
        }
    }
}

class HudOverlay {
    hudOverlay: HTMLElement | null;
    hudMonitor: HTMLElement | null;
    hudType: HTMLElement | null;
    hudState: HTMLElement | null;
    hudPressureVal: HTMLElement | null;
    hudPressureBar: HTMLElement | null;
    hudCoord: HTMLElement | null;
    disconnected: boolean = false;
    lastUpdateMs: number = 0;
    lastType: string = "";
    lastState: string = "";
    lastPct: number = -1;
    lastCoordX: number = -1;
    lastCoordY: number = -1;

    constructor() {
        this.hudOverlay = document.getElementById("hud_overlay");
        this.hudMonitor = document.getElementById("hud_monitor");
        this.hudType = document.getElementById("hud_type");
        this.hudState = document.getElementById("hud_state");
        this.hudPressureVal = document.getElementById("hud_pressure_val");
        this.hudPressureBar = document.getElementById("hud_pressure_bar");
        this.hudCoord = document.getElementById("hud_coord");
        this.syncVisibility();
    }

    syncVisibility() {
        if (!this.hudOverlay) return;
        let mode = settings ? settings.getEffectiveHudMode() : "status";
        if (this.disconnected) {
            this.hudOverlay.classList.add("disconnected-force");
            this.hudOverlay.classList.remove("hide");
            this.hudOverlay.classList.add("status-only");
            if (this.hudState && this.lastState !== "disconnected") {
                this.lastState = "disconnected";
                this.hudState.textContent = "DISCONNECTED";
                this.hudState.className = "hud-item disconnected";
            }
            return;
        }
        this.hudOverlay.classList.remove("disconnected-force");
        this.hudOverlay.classList.toggle("hide", mode === "off");
        this.hudOverlay.classList.toggle("status-only", mode === "status");
        if (this.lastState === "disconnected" && this.hudState) {
            this.lastState = "idle";
            this.hudState.textContent = "IDLE";
            this.hudState.className = "hud-item";
        }
    }

    setDisconnected(disconnected: boolean) {
        if (this.disconnected === disconnected) return;
        this.disconnected = disconnected;
        this.syncVisibility();
    }

    setMonitor(name: string) {
        if (!this.hudMonitor) return;
        let m = name.match(/Display\s+(\d+)/i);
        if (m) {
            this.hudMonitor.textContent = `DISP ${m[1]}`;
        } else if (name.toLowerCase().includes("all")) {
            this.hudMonitor.textContent = "ALL";
        } else {
            this.hudMonitor.textContent = name.slice(0, 6).toUpperCase();
        }
    }

    applyStateBadge(state: string) {
        this.lastState = state;
        if (!this.hudState) return;
        switch (state) {
            case "contact":
                this.hudState.textContent = "CONTACT";
                this.hudState.className = "hud-item contact";
                break;
            case "hover":
                this.hudState.textContent = "HOVER";
                this.hudState.className = "hud-item hover";
                break;
            case "barrel":
                this.hudState.textContent = "BARREL";
                this.hudState.className = "hud-item barrel";
                break;
            case "eraser":
                this.hudState.textContent = "ERASER";
                this.hudState.className = "hud-item eraser";
                break;
            default:
                this.hudState.textContent = "IDLE";
                this.hudState.className = "hud-item";
                break;
        }
    }

    update(pointerType: string, state: string, pressure: number, normX: number, normY: number, nowMs: number) {
        if (this.disconnected || !this.hudState) return;
        let mode = settings ? settings.getEffectiveHudMode() : "status";
        if (mode === "off") return;

        // Fast zero-allocation path for default "status" mode: only touch DOM on state transition
        if (mode === "status") {
            if (state !== this.lastState) {
                this.applyStateBadge(state);
            }
            return;
        }

        let stateChanged = state !== this.lastState || pointerType !== this.lastType;
        if (!stateChanged && nowMs - this.lastUpdateMs < 50) {
            return;
        }
        this.lastUpdateMs = nowMs;

        if (pointerType !== this.lastType) {
            this.lastType = pointerType;
            if (this.hudType) {
                if (pointerType === "pen") this.hudType.textContent = "PEN";
                else if (pointerType === "touch") this.hudType.textContent = "TOUCH";
                else if (pointerType === "mouse") this.hudType.textContent = "MOUSE";
                else this.hudType.textContent = "UNK";
            }
        }

        if (state !== this.lastState) {
            this.applyStateBadge(state);
        }

        let pct = Math.max(0, Math.min(100, Math.round(pressure * 100)));
        if (pct !== this.lastPct) {
            this.lastPct = pct;
            let pctStr = PCT_STRINGS[pct];
            if (this.hudPressureVal) this.hudPressureVal.textContent = pctStr;
            if (this.hudPressureBar) this.hudPressureBar.style.width = pctStr;
        }

        let cx = Math.round(normX * 1000);
        let cy = Math.round(normY * 1000);
        if (cx !== this.lastCoordX || cy !== this.lastCoordY) {
            this.lastCoordX = cx;
            this.lastCoordY = cy;
            if (this.hudCoord) {
                this.hudCoord.textContent = `X: ${normX.toFixed(3)} | Y: ${normY.toFixed(3)}`;
            }
        }
    }
}

const enum PointerEventCode {
    DOWN = 1,
    UP = 2,
    MOVE = 3,
    CANCEL = 4,
    ENTER = 5,
    LEAVE = 6,
}

function pointerTypeToByte(t: string): number {
    if (t === "pen") return 1;
    if (t === "touch") return 2;
    if (t === "mouse") return 3;
    return 0;
}

const BINARY_EVENT_BYTES = 20;
const TWIST_DISABLED = 0xFFFF;
const STRAY_ZERO_CONTACT_MIN_EVENTS = 4;
const STRAY_ZERO_CONTACT_MIN_MS = 120;

class PenAngleFilter {
    hasSeenTwist: boolean = false;
    hasTwistAnchor: boolean = false;
    hasTwistOutput: boolean = false;
    lastRawTwist: number = 0;
    unwrappedRawTwist: number = 0;
    anchorRawTwist: number = 0;
    targetTwist: number = 0;
    smoothedTwist: number = 0;

    hasTiltAnchor: boolean = false;
    smoothedTiltX: number = 0;
    smoothedTiltY: number = 0;

    // Pre-allocated scalar output fields (zero object allocation on 240Hz hot path)
    outTwist: number = TWIST_DISABLED;
    outTiltX: number = 0;
    outTiltY: number = 0;

    lastTimeMs: number = 0;

    onLeave() {
        // Keep smoothedTwist across lifts to avoid sudden brush angle snaps on touch-down
        this.hasTwistAnchor = false;
        this.hasTiltAnchor = false;
        this.lastTimeMs = 0;
    }

    process(
        rawTwist: number,
        rawTiltX: number,
        rawTiltY: number,
        timeMs: number,
        rotationSensitivity: number,
        tiltSensitivity: number,
        angleSmoothing: number
    ) {
        if (rotationSensitivity <= 0.001 && tiltSensitivity <= 0.001) {
            this.hasTwistAnchor = false;
            this.hasTiltAnchor = false;
            this.smoothedTiltX = 0;
            this.smoothedTiltY = 0;
            this.lastTimeMs = 0;
            this.outTwist = TWIST_DISABLED;
            this.outTiltX = 0;
            this.outTiltY = 0;
            return;
        }

        let dtMs = this.lastTimeMs > 0 ? Math.max(0.5, Math.min(100, timeMs - this.lastTimeMs)) : 0;
        this.lastTimeMs = timeMs;

        // 1. Barrel Roll (twist) with unwrapped shortest-angle delta + hysteresis deadband + EMA
        let outTwist = TWIST_DISABLED;
        if (rotationSensitivity <= 0.001) {
            this.hasTwistAnchor = false;
        } else {
            let normRaw = ((rawTwist % 360) + 360) % 360;
            if (!this.hasSeenTwist && normRaw !== 0) {
                this.hasSeenTwist = true;
            }
            if (this.hasSeenTwist) {
                if (!this.hasTwistAnchor) {
                    this.lastRawTwist = normRaw;
                    this.unwrappedRawTwist = normRaw;
                    this.anchorRawTwist = normRaw;
                    if (!this.hasTwistOutput) {
                        this.targetTwist = normRaw;
                        this.smoothedTwist = normRaw;
                        this.hasTwistOutput = true;
                    }
                    this.hasTwistAnchor = true;
                } else {
                    let delta = ((normRaw - this.lastRawTwist + 540) % 360) - 180;
                    this.lastRawTwist = normRaw;
                    this.unwrappedRawTwist += delta;

                    let deadband = angleSmoothing <= 0.001 ? 0 : (0.5 + angleSmoothing * 2.5);
                    let diff = this.unwrappedRawTwist - this.anchorRawTwist;
                    if (Math.abs(diff) > deadband) {
                        let moved = diff > 0 ? (diff - deadband) : (diff + deadband);
                        this.anchorRawTwist += moved;
                        this.targetTwist += moved * rotationSensitivity;
                    }
                }

                let tauTwist = angleSmoothing * 60.0;
                if (tauTwist <= 0.5 || dtMs <= 0) {
                    this.smoothedTwist = this.targetTwist;
                } else {
                    let alpha = 1.0 - Math.exp(-dtMs / tauTwist);
                    this.smoothedTwist += (this.targetTwist - this.smoothedTwist) * alpha;
                }

                outTwist = Math.round(this.smoothedTwist) % 360;
                if (outTwist < 0) outTwist += 360;
            }
        }

        // 2. Tilt (tiltX, tiltY) with time-normalized EMA + radial soft deadzone + sensitivity scaling
        let outTiltX = 0;
        let outTiltY = 0;
        if (tiltSensitivity <= 0.001) {
            this.hasTiltAnchor = false;
            this.smoothedTiltX = 0;
            this.smoothedTiltY = 0;
        } else {
            let rx = Math.max(-90, Math.min(90, rawTiltX));
            let ry = Math.max(-90, Math.min(90, rawTiltY));
            if (!this.hasTiltAnchor) {
                this.smoothedTiltX = rx;
                this.smoothedTiltY = ry;
                this.hasTiltAnchor = true;
            } else {
                let tauTilt = angleSmoothing * 40.0;
                if (tauTilt <= 0.5 || dtMs <= 0) {
                    this.smoothedTiltX = rx;
                    this.smoothedTiltY = ry;
                } else {
                    let alpha = 1.0 - Math.exp(-dtMs / tauTilt);
                    this.smoothedTiltX += (rx - this.smoothedTiltX) * alpha;
                    this.smoothedTiltY += (ry - this.smoothedTiltY) * alpha;
                }
            }

            let sx = this.smoothedTiltX;
            let sy = this.smoothedTiltY;
            let tiltDeadzone = angleSmoothing <= 0.001 ? 0 : (1.0 + angleSmoothing * 2.0);
            let mag = Math.hypot(sx, sy);
            if (mag <= tiltDeadzone) {
                sx = 0;
                sy = 0;
            } else if (tiltDeadzone > 0) {
                let scale = (mag - tiltDeadzone) / mag;
                sx *= scale;
                sy *= scale;
            }

            outTiltX = Math.max(-90, Math.min(90, Math.round(sx * tiltSensitivity)));
            outTiltY = Math.max(-90, Math.min(90, Math.round(sy * tiltSensitivity)));
        }

        this.outTwist = outTwist;
        this.outTiltX = outTiltX;
        this.outTiltY = outTiltY;
    }
}

class PenStrokeFilter {
    active: boolean = false;
    lastRawX: number = 0;
    lastRawY: number = 0;
    filtX: number = 0;
    filtY: number = 0;
    edX: number = 0;
    edY: number = 0;
    filtPressure: number = 0;
    lastTimeMs: number = 0;

    // Pre-allocated scalar outputs (zero object allocation on 240Hz hot path)
    outCssX: number = 0;
    outCssY: number = 0;
    outPressure: number = 0;

    reset() {
        this.active = false;
        this.lastTimeMs = 0;
        this.edX = 0;
        this.edY = 0;
    }

    process(
        cssX: number,
        cssY: number,
        pressure: number,
        timeMs: number,
        evTypeByte: number,
        isContact: boolean,
        isEraser: boolean,
        strength: number
    ) {
        if (strength <= 0.001 || isEraser) {
            if (this.active) this.reset();
            this.outCssX = cssX;
            this.outCssY = cssY;
            this.outPressure = pressure;
            return;
        }

        const isEnd = evTypeByte === PointerEventCode.UP || evTypeByte === PointerEventCode.CANCEL;
        if (!isContact && !isEnd) {
            if (this.active) this.reset();
            this.outCssX = cssX;
            this.outCssY = cssY;
            this.outPressure = pressure;
            return;
        }

        if (evTypeByte === PointerEventCode.DOWN || !this.active) {
            this.lastRawX = cssX;
            this.lastRawY = cssY;
            this.filtX = cssX;
            this.filtY = cssY;
            this.edX = 0;
            this.edY = 0;
            this.filtPressure = pressure;
            this.lastTimeMs = timeMs;
            this.active = isContact && !isEnd;
            this.outCssX = cssX;
            this.outCssY = cssY;
            this.outPressure = pressure;
            return;
        }

        if (isEnd) {
            // Anti-lift-off-hook: hold filtered endpoint during slow release micro-drift;
            // blend forward on fast flicks so sharp tails are preserved without noise spikes.
            let dist = Math.hypot(cssX - this.filtX, cssY - this.filtY);
            if (dist <= 4.0) {
                this.outCssX = this.filtX;
                this.outCssY = this.filtY;
            } else {
                this.outCssX = this.filtX + (cssX - this.filtX) * 0.65;
                this.outCssY = this.filtY + (cssY - this.filtY) * 0.65;
            }
            this.outPressure = 0;
            this.reset();
            return;
        }

        // Active contact MOVE: isotropic 2D One Euro Filter in CSS pixels
        let dtMs = timeMs - this.lastTimeMs;
        if (dtMs <= 0.25) {
            dtMs = 4.167;
        } else if (dtMs > 120) {
            dtMs = 100.0;
        }
        let dtSec = dtMs * 0.001;
        this.lastTimeMs = timeMs;

        let vx = (cssX - this.lastRawX) / dtSec;
        let vy = (cssY - this.lastRawY) / dtSec;
        this.lastRawX = cssX;
        this.lastRawY = cssY;

        let rD = 2.0 * Math.PI * 1.0 * dtSec;
        let aD = rD / (rD + 1.0);
        this.edX += (vx - this.edX) * aD;
        this.edY += (vy - this.edY) * aD;

        let speed = Math.hypot(this.edX, this.edY);
        let s = Math.max(0, Math.min(1, strength));
        let minCutoff = 14.0 * Math.pow(0.13, s);
        let beta = 0.055 * Math.pow(0.18, s);
        let cutoff = minCutoff + beta * speed;
        let rX = 2.0 * Math.PI * cutoff * dtSec;
        let aX = rX / (rX + 1.0);

        this.filtX += (cssX - this.filtX) * aX;
        this.filtY += (cssY - this.filtY) * aX;

        let tauP = s * 18.0;
        if (pressure > 0 && tauP > 0.5) {
            let aP = 1.0 - Math.exp(-dtMs / tauP);
            this.filtPressure += (pressure - this.filtPressure) * aP;
        } else {
            this.filtPressure = pressure;
        }

        this.outCssX = this.filtX;
        this.outCssY = this.filtY;
        this.outPressure = this.filtPressure;
    }
}

class PointerHandler {
    webSocket: WebSocket;
    canvas: HTMLCanvasElement;
    hud: HudOverlay;
    angleFilter: PenAngleFilter;
    strokeFilter: PenStrokeFilter;
    lastCoalescedBatchEndTs: number = 0;
    debugOverlayEl: HTMLElement | null;
    lastDebugUpdateMs: number = 0;
    rateWindowStartMs: number = 0;
    rateEventCount: number = 0;
    currentRateHz: number = 0;
    txBuf: ArrayBuffer;
    txView: DataView;
    txViews: Uint8Array<ArrayBuffer>[] = [];
    hbBuf: ArrayBuffer;
    hbView: DataView;
    hbBytes: Uint8Array<ArrayBuffer>;
    singleEventArr: PointerEvent[] = [null as any];
    lastHoverSentMs: number = 0;
    lastHoverSentTs: number = 0;
    pendingHoverEvent: PointerEvent | null = null;
    hoverFlushTimer: any = null;
    onHoverFlush: () => void;
    isDrawingUi: boolean = false;
    activeContactPointerId: number | null = null;
    activeContactPointerType: string = "pen";
    activeContactNormX: number = 0.5;
    activeContactNormY: number = 0.5;
    activeContactButtons: number = 1;
    activeContactPressure: number = 0.1;
    activeZeroContactStreak: number = 0;
    activeZeroContactSinceMs: number = 0;
    lastContactSendWallMs: number = 0;
    contactHeartbeatTimer: any = null;
    softEraser: boolean = false;
    lastContactSentTs: number = 0;
    lastSentType: number = -1;
    lastSentButtons: number = -1;
    lastSentQx: number = -1;
    lastSentQy: number = -1;
    lastSentQp: number = -1;
    lastSentTx: number = 999;
    lastSentTy: number = 999;
    lastSentTwist: number = -1;

    constructor(webSocket: WebSocket, hud: HudOverlay) {
        this.webSocket = webSocket;
        this.canvas = document.getElementById("tablet_canvas") as HTMLCanvasElement;
        this.hud = hud;
        this.angleFilter = new PenAngleFilter();
        this.strokeFilter = new PenStrokeFilter();
        this.debugOverlayEl = document.getElementById("debug_overlay");
        this.txBuf = new ArrayBuffer(32 * BINARY_EVENT_BYTES);
        this.txView = new DataView(this.txBuf);
        this.rebuildTxViews(32);
        this.hbBuf = new ArrayBuffer(BINARY_EVENT_BYTES);
        this.hbView = new DataView(this.hbBuf);
        this.hbBytes = new Uint8Array(this.hbBuf, 0, BINARY_EVENT_BYTES);

        this.onHoverFlush = () => {
            this.hoverFlushTimer = null;
            let pending = this.pendingHoverEvent;
            this.pendingHoverEvent = null;
            if (pending) {
                this.onPointer(pending, PointerEventCode.MOVE);
            }
        };

        this.canvas.onpointerdown = (e) => this.onPointer(e, PointerEventCode.DOWN);
        this.canvas.onpointerup = (e) => this.onPointer(e, PointerEventCode.UP);
        this.canvas.onpointercancel = (e) => this.onPointer(e, PointerEventCode.CANCEL);
        this.canvas.onpointermove = (e) => this.onPointer(e, PointerEventCode.MOVE);
        this.canvas.onpointerenter = (e) => this.onPointer(e, PointerEventCode.ENTER);
        this.canvas.onpointerleave = (e) => this.onPointer(e, PointerEventCode.LEAVE);

        this.canvas.ontouchmove = (e) => e.preventDefault();
        this.canvas.oncontextmenu = (e) => e.preventDefault();

        // Guard against stuck contact/body.drawing if pointerup/cancel fires outside #tablet_canvas
        const clearDrawingIfStuck = (e: Event) => {
            if (this.activeContactPointerId !== null) {
                if (e instanceof PointerEvent) {
                    if (e.pointerId === this.activeContactPointerId) {
                        let evType = e.type === "pointerup" ? PointerEventCode.UP : PointerEventCode.CANCEL;
                        this.releaseActiveContact(evType);
                    }
                } else {
                    this.releaseActiveContact(PointerEventCode.CANCEL);
                }
                return;
            }
            if (!this.isDrawingUi) return;
            this.setDrawingUi(false);
        };
        window.addEventListener("pointerup", clearDrawingIfStuck, { passive: true });
        window.addEventListener("pointercancel", clearDrawingIfStuck, { passive: true });
        window.addEventListener("blur", clearDrawingIfStuck);
    }

    rebuildTxViews(maxEvents: number) {
        this.txViews.length = maxEvents + 1;
        this.txViews[0] = new Uint8Array(this.txBuf, 0, 0);
        for (let i = 1; i <= maxEvents; i++) {
            this.txViews[i] = new Uint8Array(this.txBuf, 0, i * BINARY_EVENT_BYTES);
        }
    }

    ensureTxCapacity(eventCount: number) {
        let neededBytes = eventCount * BINARY_EVENT_BYTES;
        if (neededBytes > this.txBuf.byteLength) {
            let newEvents = Math.max(eventCount, (this.txBuf.byteLength / BINARY_EVENT_BYTES) * 2);
            this.txBuf = new ArrayBuffer(newEvents * BINARY_EVENT_BYTES);
            this.txView = new DataView(this.txBuf);
            this.rebuildTxViews(newEvents);
        }
    }

    setDrawingUi(drawing: boolean) {
        if (this.isDrawingUi !== drawing) {
            this.isDrawingUi = drawing;
            document.body.classList.toggle("drawing", drawing);
        }
    }

    sendSyntheticContactFrame(evTypeByte: number, buttonsByte: number, pressure: number) {
        if (this.activeContactPointerId === null) return;
        if (!this.webSocket || this.webSocket.readyState !== WebSocket.OPEN) return;
        let qx = Math.max(0, Math.min(65535, Math.round(this.activeContactNormX * 65535)));
        let qy = Math.max(0, Math.min(65535, Math.round(this.activeContactNormY * 65535)));
        let qp = Math.max(0, Math.min(65535, Math.round(Math.max(0, Math.min(1, pressure)) * 65535)));
        let v = this.hbView;
        v.setUint8(0, evTypeByte);
        v.setUint8(1, pointerTypeToByte(this.activeContactPointerType));
        v.setUint16(2, this.activeContactPointerId & 0xFFFF, true);
        v.setUint8(4, buttonsByte & 0xFF);
        v.setUint8(5, (buttonsByte & 1) ? (1 | (buttonsByte & 32)) : 0);
        v.setUint16(6, qx, true);
        v.setUint16(8, qy, true);
        v.setUint16(10, qp, true);
        v.setInt8(12, 0);
        v.setInt8(13, 0);
        v.setUint16(14, TWIST_DISABLED, true);
        v.setUint32(16, Math.round(performance.now()) & 0xFFFFFFFF, true);
        this.webSocket.send(this.hbBytes);
    }

    releaseActiveContact(evTypeByte: number) {
        let id = this.activeContactPointerId;
        if (id === null) {
            this.stopContactHeartbeat();
            this.setDrawingUi(false);
            return;
        }
        let releaseButtons = (this.softEraser && this.activeContactPointerType === "pen") ? 32 : 0;
        this.sendSyntheticContactFrame(evTypeByte, releaseButtons, 0);
        if (tabletEngine) {
            tabletEngine.endStroke(id);
        }
        try {
            if (this.canvas.hasPointerCapture && this.canvas.hasPointerCapture(id)) {
                this.canvas.releasePointerCapture(id);
            }
        } catch (_) {}
        this.activeContactPointerId = null;
        this.activeZeroContactStreak = 0;
        this.activeZeroContactSinceMs = 0;
        this.lastContactSendWallMs = 0;
        this.strokeFilter.reset();
        this.lastCoalescedBatchEndTs = 0;
        this.stopContactHeartbeat();
        this.setDrawingUi(false);
    }

    startContactHeartbeat() {
        if (this.contactHeartbeatTimer !== null) return;
        this.contactHeartbeatTimer = setInterval(() => {
            if (this.activeContactPointerId === null) {
                this.stopContactHeartbeat();
                return;
            }
            if (!this.webSocket || this.webSocket.readyState !== WebSocket.OPEN) {
                return;
            }
            let now = performance.now();
            if (now - this.lastContactSendWallMs >= 380) {
                this.sendSyntheticContactFrame(
                    PointerEventCode.MOVE,
                    this.activeContactButtons,
                    this.activeContactPressure
                );
                this.lastContactSendWallMs = now;
            }
        }, 400);
    }

    stopContactHeartbeat() {
        if (this.contactHeartbeatTimer !== null) {
            clearInterval(this.contactHeartbeatTimer);
            this.contactHeartbeatTimer = null;
        }
    }

    setSoftEraser(active: boolean) {
        if (this.softEraser === active) return;
        this.softEraser = active;
        this.lastSentButtons = -1;
        let btn = document.getElementById("btn_soft_eraser");
        if (btn) {
            btn.classList.toggle("active", active);
            btn.setAttribute("aria-pressed", active ? "true" : "false");
        }
        if (this.hud && !this.hud.disconnected) {
            if (active) {
                this.hud.applyStateBadge("eraser");
            } else if (!this.isDrawingUi) {
                this.hud.applyStateBadge("idle");
            }
        }
    }

    toggleSoftEraser() {
        this.setSoftEraser(!this.softEraser);
    }

    clearPendingHover() {
        this.pendingHoverEvent = null;
        if (this.hoverFlushTimer !== null) {
            clearTimeout(this.hoverFlushTimer);
            this.hoverFlushTimer = null;
        }
    }

    onPointer(event: PointerEvent, evTypeByte: number) {
        // Palm rejection / Stylus only mode filter (using cached primitive)
        if (settings.stylusOnly && event.pointerType !== "pen") {
            return;
        }

        let isMove = evTypeByte === PointerEventCode.MOVE;
        let nowMs = performance.now();

        if (
            event.pointerType === "pen" &&
            this.activeContactPointerId !== null &&
            this.activeContactPointerType === "pen"
        ) {
            if (event.pointerId !== this.activeContactPointerId) {
                if (evTypeByte === PointerEventCode.DOWN) {
                    // Stale pen contact missed pointerup/cancel; cancel cleanly so Windows never pairs it with the new DOWN as a double-click.
                    this.releaseActiveContact(PointerEventCode.CANCEL);
                } else {
                    return;
                }
            } else if (evTypeByte === PointerEventCode.ENTER) {
                return;
            } else if (isMove) {
                let outerHasContact = (event.buttons & 0x3F) !== 0 || event.pressure > 0;
                if (!outerHasContact) {
                    if (this.activeZeroContactStreak === 0) {
                        this.activeZeroContactSinceMs = nowMs;
                    }
                    this.activeZeroContactStreak++;
                    if (
                        this.activeZeroContactStreak < STRAY_ZERO_CONTACT_MIN_EVENTS ||
                        (nowMs - this.activeZeroContactSinceMs) < STRAY_ZERO_CONTACT_MIN_MS
                    ) {
                        return;
                    }
                    // Sustained consecutive zero-contact hover moves (>=4 events over >=120ms):
                    // browser genuinely missed pointerup; release stuck contact before handling hover.
                    this.releaseActiveContact(PointerEventCode.UP);
                } else {
                    this.activeZeroContactStreak = 0;
                    this.activeZeroContactSinceMs = 0;
                }
            } else if (evTypeByte === PointerEventCode.LEAVE) {
                try {
                    if (this.canvas.hasPointerCapture && this.canvas.hasPointerCapture(event.pointerId)) {
                        return;
                    }
                } catch (_) {}
                this.activeZeroContactStreak = 0;
                this.activeZeroContactSinceMs = 0;
            } else {
                this.activeZeroContactStreak = 0;
                this.activeZeroContactSinceMs = 0;
            }
        }

        if (evTypeByte === PointerEventCode.DOWN) {
            try {
                this.canvas.setPointerCapture(event.pointerId);
            } catch (_) {}
        } else if (evTypeByte === PointerEventCode.UP || evTypeByte === PointerEventCode.CANCEL) {
            try {
                if (this.canvas.hasPointerCapture && this.canvas.hasPointerCapture(event.pointerId)) {
                    this.canvas.releasePointerCapture(event.pointerId);
                }
            } catch (_) {}
        }

        let isPureHoverMove =
            isMove &&
            this.activeContactPointerId === null &&
            (event.buttons & 0x3F) === 0 &&
            event.pressure === 0 &&
            (this.lastSentButtons & ~32) === 0;

        let hoverInterval = settings.hoverIntervalMs;

        // Configurable hover rate limiting with trailing-edge flush (default auto = Match Monitor)
        if (isPureHoverMove) {
            if (this.isDrawingUi) {
                this.activeContactPointerId = null;
                this.activeZeroContactStreak = 0;
                this.activeZeroContactSinceMs = 0;
                this.stopContactHeartbeat();
                this.setDrawingUi(false);
            }
            this.strokeFilter.reset();
            this.lastCoalescedBatchEndTs = 0;
            // Suppress hover frames while an Office KeyTip sequence (e.g. Alt -> D -> L) is running
            // so Windows Ink pointer messages cannot dismiss the Ribbon KeyTips mid-sequence.
            if (shortcutManager && shortcutManager.seqRunning) {
                this.clearPendingHover();
                return;
            }
            if (hoverInterval > 0) {
                let elapsed = nowMs - this.lastHoverSentMs;
                if (elapsed < hoverInterval) {
                    this.pendingHoverEvent = event;
                    if (this.hoverFlushTimer === null) {
                        let delay = Math.max(1, Math.ceil(hoverInterval - elapsed));
                        this.hoverFlushTimer = setTimeout(this.onHoverFlush, delay);
                    }
                    return;
                }
            }
            if ((this.webSocket.bufferedAmount || 0) > 8192) {
                return;
            }
            this.clearPendingHover();
        } else {
            this.clearPendingHover();
            this.lastHoverSentTs = 0;
            if (!isMove) {
                this.lastContactSentTs = 0;
                this.lastCoalescedBatchEndTs = 0;
            }
        }

        let rect = tabletEngine.getCanvasRect();
        let ar = tabletEngine.activeRect;
        let minP = settings.minPressure;
        let gamma = settings.gamma;
        let strokeSmooth = settings.strokeSmoothing;
        let rotSens = settings.rotationSensitivity;
        let tiltSens = settings.tiltSensitivity;
        let angleSmooth = settings.angleSmoothing;
        let anglesEnabled = rotSens > 0.001 || tiltSens > 0.001;
        let contactInterval = settings.contactIntervalMs;
        let previewActive = settings.isStrokePreviewActive();
        let hudActive = settings.isHudActive();
        let debugActive = settings.debugOverlay && this.debugOverlayEl !== null;

        // Collect coalesced events for active contact moves and high/auto-rate hover moves;
        // single-sample hover falls back to the pre-allocated 1-element array (zero GC)
        let rawEvents: PointerEvent[] | null = null;
        let collectCoalesced =
            isMove &&
            (!isPureHoverMove || settings.hoverRateHz === 0 || settings.hoverRateHz >= 60) &&
            typeof (event as any).getCoalescedEvents === "function";
        if (collectCoalesced) {
            try {
                rawEvents = (event as any).getCoalescedEvents();
            } catch (_) {}
        }
        let usedSingleArr = false;
        if (!rawEvents || rawEvents.length === 0) {
            this.singleEventArr[0] = event;
            rawEvents = this.singleEventArr;
            usedSingleArr = true;
        }

        let count = rawEvents.length;
        this.ensureTxCapacity(count);
        let view = this.txView;
        let written = 0;
        let isLeave = evTypeByte === PointerEventCode.LEAVE || evTypeByte === PointerEventCode.CANCEL;

        // Detect collapsed or non-monotonic Safari coalesced timestamps
        let synthesizeTs = false;
        if (count > 1) {
            let prevT = rawEvents[0].timeStamp || 0;
            let lastT = rawEvents[count - 1].timeStamp || 0;
            if (lastT <= prevT) {
                synthesizeTs = true;
            } else {
                for (let k = 1; k < count; k++) {
                    let curT = rawEvents[k].timeStamp || 0;
                    if (curT <= prevT) {
                        synthesizeTs = true;
                        break;
                    }
                    prevT = curT;
                }
            }
        }
        let batchEndTs = event.timeStamp || nowMs;
        let synthStartTs = batchEndTs;
        let synthSpanTs = 0;
        if (synthesizeTs) {
            let deltaBatch = batchEndTs - this.lastCoalescedBatchEndTs;
            synthSpanTs = (this.lastCoalescedBatchEndTs > 0 && deltaBatch > 0 && deltaBatch <= 60)
                ? deltaBatch
                : (count * 4.167);
            synthStartTs = batchEndTs - synthSpanTs;
        }

        let outerButtons = event.buttons & 0x3F;
        let outerIsContact =
            evTypeByte === PointerEventCode.DOWN ||
            (isMove && (outerButtons !== 0 || event.pressure > 0));
        let mappedOuterPressure = event.pressure;
        if (mappedOuterPressure > 0) {
            if (gamma > 0 && Math.abs(gamma - 1.0) > 0.01) {
                mappedOuterPressure = Math.pow(mappedOuterPressure, 1.0 / gamma);
            }
            mappedOuterPressure = Math.max(minP, Math.min(1.0, mappedOuterPressure));
        }

        for (let i = 0; i < count; i++) {
            let ev = rawEvents[i];
            let evPointerId = event.pointerId;
            let evTs = synthesizeTs
                ? (synthStartTs + ((i + 1) / count) * synthSpanTs)
                : (ev.timeStamp || nowMs);
            let cssX = ev.clientX - rect.left;
            let cssY = ev.clientY - rect.top;

            // Pressure curve & sensitivity mapping
            let pressure = ev.pressure;
            if (pressure > 0) {
                if (gamma > 0 && Math.abs(gamma - 1.0) > 0.01) {
                    pressure = Math.pow(pressure, 1.0 / gamma);
                }
                pressure = Math.max(minP, Math.min(1.0, pressure));
            }

            let evPointerType = ev.pointerType || event.pointerType || "pen";

            if (
                outerIsContact &&
                isMove &&
                evPointerType === "pen" &&
                i < count - 1 &&
                (ev.buttons & 0x3F) === 0 &&
                pressure === 0
            ) {
                continue;
            }

            // Preserve outer buttons if Safari coalesced sub-event omits it while pressure > 0
            let evButtons = ev.buttons || (outerIsContact ? outerButtons : 0);
            if (evTypeByte === PointerEventCode.DOWN && (evButtons & 3) === 0) {
                evButtons |= 1;
            } else if (outerIsContact && isMove && (evButtons & 3) === 0 && pressure === 0) {
                evButtons |= outerButtons || 1;
            }
            if (outerIsContact && isMove && evPointerType === "pen" && pressure === 0) {
                pressure = mappedOuterPressure > 0
                    ? mappedOuterPressure
                    : (this.activeContactPressure > 0 ? this.activeContactPressure : Math.max(minP, 0.05));
            }
            let isContact = (evButtons & 1) !== 0 || evTypeByte === PointerEventCode.DOWN || pressure > 0;
            let isSoftEraser = this.softEraser && evPointerType === "pen";
            if (isSoftEraser) {
                evButtons |= 32;
            }
            let isEraserActive = (evButtons & 32) !== 0;

            // Feed EVERY 240Hz coalesced sample into the stroke filter BEFORE transmission gating
            if (evPointerType === "pen") {
                if (strokeSmooth > 0.001) {
                    this.strokeFilter.process(
                        cssX,
                        cssY,
                        pressure,
                        evTs,
                        evTypeByte,
                        isContact,
                        isEraserActive,
                        strokeSmooth
                    );
                    cssX = this.strokeFilter.outCssX;
                    cssY = this.strokeFilter.outCssY;
                    pressure = this.strokeFilter.outPressure;
                } else if (this.strokeFilter.active) {
                    this.strokeFilter.reset();
                }
            }

            let normX = (cssX - ar.x) / ar.w;
            let normY = (cssY - ar.y) / ar.h;
            normX = Math.max(0, Math.min(1, normX));
            normY = Math.max(0, Math.min(1, normY));

            if (i === count - 1) {
                let drawingNow = isContact && !isLeave && evTypeByte !== PointerEventCode.UP;
                if (drawingNow) {
                    this.activeContactPointerId = evPointerId;
                    this.activeContactPointerType = evPointerType;
                    this.activeContactNormX = normX;
                    this.activeContactNormY = normY;
                    this.activeContactButtons = evButtons & 0xFF;
                    this.activeContactPressure = pressure;
                    this.startContactHeartbeat();
                } else if (this.activeContactPointerId === evPointerId || evTypeByte === PointerEventCode.UP || isLeave) {
                    this.activeContactPointerId = null;
                    this.activeZeroContactStreak = 0;
                    this.activeZeroContactSinceMs = 0;
                    this.stopContactHeartbeat();
                }
                this.setDrawingUi(drawingNow);
            }

            if (hudActive && i === count - 1) {
                let state = "hover";
                if (isEraserActive) state = "eraser";
                else if (evButtons & 2) state = "barrel";
                else if (isContact) state = "contact";
                else if (isLeave) state = "idle";
                this.hud.update(evPointerType, state, pressure, normX, normY, nowMs);
            }

            if (previewActive) {
                if (evTypeByte === PointerEventCode.DOWN || (isMove && isContact)) {
                    tabletEngine.addPoint(evPointerId, cssX, cssY, pressure, nowMs, isEraserActive);
                } else if (evTypeByte === PointerEventCode.UP || isLeave) {
                    tabletEngine.endStroke(evPointerId);
                }
            }

            let rawTiltX = 0;
            let rawTiltY = 0;
            let rawTwist = 0;
            let tx = 0;
            let ty = 0;
            let outTwist = TWIST_DISABLED;
            if (evPointerType === "pen") {
                if (anglesEnabled || debugActive) {
                    rawTiltX = (typeof ev.tiltX === "number" ? ev.tiltX : event.tiltX) || 0;
                    rawTiltY = (typeof ev.tiltY === "number" ? ev.tiltY : event.tiltY) || 0;
                    rawTwist = (typeof ev.twist === "number" ? ev.twist : (typeof event.twist === "number" ? event.twist : 0)) || 0;
                }
                if (anglesEnabled) {
                    this.angleFilter.process(
                        rawTwist,
                        rawTiltX,
                        rawTiltY,
                        ev.timeStamp || nowMs,
                        rotSens,
                        tiltSens,
                        angleSmooth
                    );
                    tx = this.angleFilter.outTiltX;
                    ty = this.angleFilter.outTiltY;
                    outTwist = this.angleFilter.outTwist;
                    if (isLeave && i === count - 1) {
                        this.angleFilter.onLeave();
                    }
                } else if (this.angleFilter.hasTwistAnchor || this.angleFilter.hasTiltAnchor) {
                    this.angleFilter.onLeave();
                    this.angleFilter.smoothedTiltX = 0;
                    this.angleFilter.smoothedTiltY = 0;
                }
            }

            if (isMove && isContact && contactInterval > 0 && this.lastContactSentTs > 0) {
                let dtContact = evTs - this.lastContactSentTs;
                if (dtContact >= 0 && dtContact < contactInterval) {
                    continue;
                }
            }
            if (isPureHoverMove && count > 1 && hoverInterval > 0 && i < count - 1 && this.lastHoverSentTs > 0) {
                let dtHover = evTs - this.lastHoverSentTs;
                if (dtHover >= 0 && dtHover < hoverInterval) {
                    continue;
                }
            }

            if (debugActive && i === count - 1 && nowMs - this.lastDebugUpdateMs >= 100) {
                this.lastDebugUpdateMs = nowMs;
                let twistStr = outTwist === TWIST_DISABLED ? "OFF" : `${outTwist}°`;
                let modeStr = isContact ? "Draw" : "Hover";
                this.debugOverlayEl.textContent =
                    `${modeStr} ${this.currentRateHz} Hz | Smooth: ${Math.round(strokeSmooth * 100)}% | Twist: ${Math.round(rawTwist)}° → ${twistStr} (${Math.round(rotSens * 100)}%) | ` +
                    `Tilt: (${Math.round(rawTiltX)},${Math.round(rawTiltY)}) → (${tx},${ty}) (${Math.round(tiltSens * 100)}%) | Wake: ${screenWakeLock.getStatusLabel()}`;
            }

            let qx = Math.max(0, Math.min(65535, Math.round(normX * 65535)));
            let qy = Math.max(0, Math.min(65535, Math.round(normY * 65535)));
            let qp = Math.max(0, Math.min(65535, Math.round(pressure * 65535)));
            let buttonsByte = evButtons & 0xFF;

            // Deduplicate identical / sub-noise hover or static move events
            if (isMove && evTypeByte === this.lastSentType && buttonsByte === this.lastSentButtons) {
                if ((buttonsByte & ~32) === 0 && qp === 0) {
                    if (Math.abs(qx - this.lastSentQx) <= 1 &&
                        Math.abs(qy - this.lastSentQy) <= 1 &&
                        tx === this.lastSentTx &&
                        ty === this.lastSentTy &&
                        outTwist === this.lastSentTwist) {
                        continue;
                    }
                } else if (qx === this.lastSentQx &&
                           qy === this.lastSentQy &&
                           qp === this.lastSentQp &&
                           tx === this.lastSentTx &&
                           ty === this.lastSentTy &&
                           outTwist === this.lastSentTwist) {
                    continue;
                }
            }

            if (isContact) {
                this.lastContactSentTs = evTs;
            } else if (isPureHoverMove) {
                this.lastHoverSentTs = evTs;
            }

            let btn = ev.button;
            if (btn === 2) btn = 1;
            else if (btn === 1) btn = 2;
            let buttonBit = btn < 0 ? 0 : 1 << btn;
            if (isSoftEraser && isContact) {
                buttonBit |= 32;
            }

            let offset = written * BINARY_EVENT_BYTES;
            view.setUint8(offset + 0, evTypeByte);
            view.setUint8(offset + 1, pointerTypeToByte(evPointerType));
            view.setUint16(offset + 2, evPointerId & 0xFFFF, true);
            view.setUint8(offset + 4, buttonsByte);
            view.setUint8(offset + 5, buttonBit & 0xFF);
            view.setUint16(offset + 6, qx, true);
            view.setUint16(offset + 8, qy, true);
            view.setUint16(offset + 10, qp, true);
            view.setInt8(offset + 12, tx);
            view.setInt8(offset + 13, ty);
            view.setUint16(offset + 14, outTwist & 0xFFFF, true);
            view.setUint32(offset + 16, Math.round(ev.timeStamp) & 0xFFFFFFFF, true);

            this.lastSentType = evTypeByte;
            this.lastSentButtons = buttonsByte;
            this.lastSentQx = qx;
            this.lastSentQy = qy;
            this.lastSentQp = qp;
            this.lastSentTx = tx;
            this.lastSentTy = ty;
            this.lastSentTwist = outTwist;
            written++;
        }

        if (usedSingleArr) {
            this.singleEventArr[0] = null as any;
        }

        if (isMove && !isPureHoverMove) {
            this.lastCoalescedBatchEndTs = batchEndTs;
        }

        if (written > 0 && this.webSocket.readyState === WebSocket.OPEN) {
            if (isPureHoverMove) {
                this.lastHoverSentMs = nowMs;
            }
            if (this.activeContactPointerId !== null) {
                this.lastContactSendWallMs = nowMs;
            }
            if (debugActive) {
                if (this.rateWindowStartMs === 0) {
                    this.rateWindowStartMs = nowMs;
                    this.rateEventCount = 0;
                }
                this.rateEventCount += written;
                let span = nowMs - this.rateWindowStartMs;
                if (span >= 500) {
                    this.currentRateHz = Math.round((this.rateEventCount * 1000) / span);
                    this.rateWindowStartMs = nowMs;
                    this.rateEventCount = 0;
                }
            }
            this.webSocket.send(this.txViews[written]);
        }
    }
}

const WAKE_LOCK_RETRY_DELAYS_MS = [300, 1000, 3000, 8000];
const WAKE_LOCK_WATCHDOG_MS = 15000;
const WAKE_LOCK_LOG_THROTTLE_MS = 30000;

class ScreenWakeLock {
    sentinel: any = null;
    shouldHold: boolean = false;
    requestInFlight: boolean = false;
    requestGen: number = 0;
    intentionalReleases: WeakSet<object> = new WeakSet();
    retryTimer: any = null;
    retryAttempt: number = 0;
    watchdogTimer: any = null;
    loggedUnsupported: boolean = false;
    lastError: string = "";
    lastWarnKey: string = "";
    lastWarnMs: number = 0;
    unexpectedReleaseCount: number = 0;
    hadFailureOrDrop: boolean = false;

    isSupported(): boolean {
        let nav: any = typeof navigator !== "undefined" ? navigator : null;
        return !!(nav && nav.wakeLock && typeof nav.wakeLock.request === "function");
    }

    pruneStaleSentinel(): boolean {
        if (this.sentinel !== null && this.sentinel.released === true) {
            this.sentinel = null;
            return true;
        }
        return false;
    }

    hasActiveLock(): boolean {
        this.pruneStaleSentinel();
        return this.sentinel !== null;
    }

    needsAcquire(): boolean {
        return this.shouldHold &&
            !this.hasActiveLock() &&
            !this.requestInFlight &&
            document.visibilityState === "visible" &&
            this.isSupported();
    }

    getStatusLabel(): string {
        if (!this.shouldHold) return "Off";
        if (!this.isSupported()) return "Unsupported";
        if (this.hasActiveLock()) return "Active";
        if (this.requestInFlight) return "Acquiring";
        if (this.lastError) return `Blocked (${this.lastError})`;
        return "Pending";
    }

    clearRetryTimer() {
        if (this.retryTimer !== null) {
            clearTimeout(this.retryTimer);
            this.retryTimer = null;
        }
    }

    startWatchdog() {
        if (!this.shouldHold || document.visibilityState !== "visible" || !this.isSupported()) {
            return;
        }
        if (this.watchdogTimer !== null) {
            return;
        }
        this.watchdogTimer = setInterval(() => this.onWatchdogTick(), WAKE_LOCK_WATCHDOG_MS);
    }

    stopWatchdog() {
        if (this.watchdogTimer !== null) {
            clearInterval(this.watchdogTimer);
            this.watchdogTimer = null;
        }
    }

    onWatchdogTick() {
        if (!this.shouldHold || document.visibilityState !== "visible") {
            this.stopWatchdog();
            return;
        }
        if (this.pruneStaleSentinel()) {
            this.unexpectedReleaseCount++;
            this.hadFailureOrDrop = true;
            this.retryAttempt = 0;
            this.logRateLimited(
                LogLevel.INFO,
                "stale-sentinel",
                `Screen Wake Lock sentinel became released silently (count=${this.unexpectedReleaseCount}); re-acquiring`
            );
        }
        if (!this.hasActiveLock() && !this.requestInFlight) {
            this.acquire("watchdog");
        }
    }

    logRateLimited(level: LogLevel, key: string, msg: string) {
        let now = Date.now();
        if (this.lastWarnKey === key && now - this.lastWarnMs < WAKE_LOCK_LOG_THROTTLE_MS) {
            return;
        }
        this.lastWarnKey = key;
        this.lastWarnMs = now;
        log(level, msg);
    }

    setActive(active: boolean) {
        this.shouldHold = active;
        if (active) {
            this.retryAttempt = 0;
            if (document.visibilityState === "visible") {
                this.startWatchdog();
                this.acquire("activate");
            }
        } else {
            this.stopWatchdog();
            this.clearRetryTimer();
            this.release(true);
        }
    }

    onPageHidden() {
        this.stopWatchdog();
        this.clearRetryTimer();
        this.release(false);
    }

    onPageVisible(reason: string) {
        if (!this.shouldHold || document.visibilityState !== "visible") {
            return;
        }
        this.retryAttempt = 0;
        this.clearRetryTimer();
        this.startWatchdog();
        if (!this.hasActiveLock()) {
            this.acquire(reason);
        }
    }

    onUserGesture() {
        if (!this.shouldHold || document.visibilityState !== "visible" || this.hasActiveLock() || this.requestInFlight) {
            return;
        }
        this.retryAttempt = 0;
        this.clearRetryTimer();
        this.startWatchdog();
        this.acquire("gesture");
    }

    scheduleRetry(reason: string) {
        if (!this.shouldHold ||
            document.visibilityState !== "visible" ||
            this.hasActiveLock() ||
            this.retryTimer !== null ||
            !this.isSupported()) {
            return;
        }
        if (this.retryAttempt >= WAKE_LOCK_RETRY_DELAYS_MS.length) {
            return;
        }
        let delay = WAKE_LOCK_RETRY_DELAYS_MS[this.retryAttempt++];
        this.retryTimer = setTimeout(() => {
            this.retryTimer = null;
            this.acquire(`retry:${reason}`);
        }, delay);
    }

    acquire(reason: string = "manual") {
        if (!this.shouldHold || this.hasActiveLock() || this.requestInFlight) {
            return;
        }
        if (document.visibilityState !== "visible") {
            return;
        }
        if (!this.isSupported()) {
            if (!this.loggedUnsupported) {
                this.loggedUnsupported = true;
                log(LogLevel.INFO, "Screen Wake Lock API unavailable (requires HTTPS secure context)");
            }
            return;
        }
        this.clearRetryTimer();
        this.requestInFlight = true;
        const gen = ++this.requestGen;
        (navigator as any).wakeLock.request("screen").then(
            (sentinel: any) => {
                if (gen === this.requestGen) {
                    this.requestInFlight = false;
                }
                if (gen !== this.requestGen || !this.shouldHold || document.visibilityState !== "visible") {
                    if (sentinel && typeof sentinel === "object") {
                        this.intentionalReleases.add(sentinel);
                    }
                    if (sentinel && typeof sentinel.release === "function") {
                        sentinel.release().catch(() => {});
                    }
                    return;
                }
                if (!sentinel || sentinel.released === true) {
                    this.hadFailureOrDrop = true;
                    this.scheduleRetry("immediate-release");
                    return;
                }
                this.sentinel = sentinel;
                this.lastError = "";
                this.retryAttempt = 0;
                this.clearRetryTimer();
                this.startWatchdog();
                if (typeof sentinel.addEventListener === "function") {
                    sentinel.addEventListener("release", () => {
                        let intentional = this.intentionalReleases.has(sentinel);
                        if (this.sentinel === sentinel) {
                            this.sentinel = null;
                        }
                        if (!intentional && this.shouldHold && document.visibilityState === "visible") {
                            this.unexpectedReleaseCount++;
                            this.hadFailureOrDrop = true;
                            this.retryAttempt = 0;
                            this.logRateLimited(
                                LogLevel.INFO,
                                "os-release",
                                `Screen Wake Lock released by system (count=${this.unexpectedReleaseCount}); retrying`
                            );
                            this.scheduleRetry("os-release");
                        }
                    });
                }
                if (this.hadFailureOrDrop) {
                    this.hadFailureOrDrop = false;
                    log(LogLevel.INFO, `Screen Wake Lock recovered (${reason})`);
                } else {
                    log(LogLevel.DEBUG, `Screen Wake Lock acquired (${reason})`);
                }
            },
            (err: any) => {
                if (gen === this.requestGen) {
                    this.requestInFlight = false;
                }
                if (gen !== this.requestGen || !this.shouldHold || document.visibilityState !== "visible") {
                    return;
                }
                let errName = (err && err.name) ? String(err.name) : String(err || "Error");
                this.lastError = errName;
                this.hadFailureOrDrop = true;
                this.logRateLimited(
                    LogLevel.WARN,
                    `err:${errName}`,
                    `Screen Wake Lock request failed (${reason}): ${errName}`
                );
                this.scheduleRetry(reason);
            }
        );
    }

    release(resetState: boolean = false) {
        this.requestGen++;
        this.requestInFlight = false;
        this.clearRetryTimer();
        let s = this.sentinel;
        this.sentinel = null;
        if (s && typeof s === "object") {
            this.intentionalReleases.add(s);
        }
        if (s && typeof s.release === "function") {
            s.release().catch(() => {});
        }
        if (resetState) {
            this.retryAttempt = 0;
            this.lastError = "";
            this.lastWarnKey = "";
            this.lastWarnMs = 0;
            this.unexpectedReleaseCount = 0;
            this.hadFailureOrDrop = false;
        }
    }
}

type ShortcutModifier = "ControlLeft" | "ShiftLeft" | "AltLeft" | "MetaLeft";

interface ShortcutKeyStep {
    code: string;
    key: string;
}

type ShortcutAction =
    | { kind: "chord"; modifiers: ShortcutModifier[]; code: string; key: string }
    | { kind: "sequence"; steps: ShortcutKeyStep[]; delayMs?: number }
    | { kind: "wheel"; dy: number; ctrl?: boolean };

interface ShortcutItem {
    id: string;
    label: string;
    icon?: string;
    action: ShortcutAction;
}

interface ShortcutKeyOption {
    code: string;
    key: string;
    label: string;
}

const SHORTCUTS_STORAGE_KEY = "weylus_shortcuts_v3";
const PREV_SHORTCUTS_STORAGE_KEY = "weylus_shortcuts_v2";
const LEGACY_SHORTCUTS_STORAGE_KEY = "weylus_shortcuts_v1";

const LEGACY_LABEL_TRANSLATIONS: { [key: string]: string } = {
    "\u64a4\u9500": "Undo",
    "\u91cd\u505a": "Redo",
    "\u653e\u5927": "Zoom+",
    "\u7f29\u5c0f": "Zoom-",
    "\u5957\u7d22": "Lasso",
    "\u590d\u5236": "Copy",
    "\u7c98\u8d34": "Paste",
    "\u526a\u5207": "Cut",
    "\u5220\u9664": "Del",
    "\u4e0a\u9875": "PgUp",
    "\u4e0b\u9875": "PgDn",
    "\u653e\u6620": "Slide",
    "\u753b\u7b14": "Pen",
    "\u6fc0\u5149": "Laser",
    "\u5168\u9009": "All",
    "\u4fdd\u5b58": "Save",
    "\u56de\u8f66": "Enter",
    "\u516c\u5f0f": "Eq",
    "\u7b141": "Pen 1",
    "\u7b142": "Pen 2",
    "\u7b143": "Pen 3",
    "\u6587\u672c": "Type",
    "\u622a\u56fe": "Snip",
    "\u65b0\u9875": "NewPg",
    "PPT\u7b14": "PPTPen",
};

const SHORTCUT_KEY_OPTIONS: ShortcutKeyOption[] = [
    { code: "KeyA", key: "a", label: "A" },
    { code: "KeyB", key: "b", label: "B" },
    { code: "KeyC", key: "c", label: "C" },
    { code: "KeyD", key: "d", label: "D" },
    { code: "KeyE", key: "e", label: "E" },
    { code: "KeyF", key: "f", label: "F" },
    { code: "KeyG", key: "g", label: "G" },
    { code: "KeyH", key: "h", label: "H" },
    { code: "KeyI", key: "i", label: "I" },
    { code: "KeyJ", key: "j", label: "J" },
    { code: "KeyK", key: "k", label: "K" },
    { code: "KeyL", key: "l", label: "L" },
    { code: "KeyM", key: "m", label: "M" },
    { code: "KeyN", key: "n", label: "N" },
    { code: "KeyO", key: "o", label: "O" },
    { code: "KeyP", key: "p", label: "P" },
    { code: "KeyQ", key: "q", label: "Q" },
    { code: "KeyR", key: "r", label: "R" },
    { code: "KeyS", key: "s", label: "S" },
    { code: "KeyT", key: "t", label: "T" },
    { code: "KeyU", key: "u", label: "U" },
    { code: "KeyV", key: "v", label: "V" },
    { code: "KeyW", key: "w", label: "W" },
    { code: "KeyX", key: "x", label: "X" },
    { code: "KeyY", key: "y", label: "Y" },
    { code: "KeyZ", key: "z", label: "Z" },
    { code: "Digit1", key: "1", label: "1" },
    { code: "Digit2", key: "2", label: "2" },
    { code: "Digit3", key: "3", label: "3" },
    { code: "Digit4", key: "4", label: "4" },
    { code: "Digit5", key: "5", label: "5" },
    { code: "Digit6", key: "6", label: "6" },
    { code: "Digit7", key: "7", label: "7" },
    { code: "Digit8", key: "8", label: "8" },
    { code: "Digit9", key: "9", label: "9" },
    { code: "Digit0", key: "0", label: "0" },
    { code: "Equal", key: "=", label: "= / +" },
    { code: "Minus", key: "-", label: "- / _" },
    { code: "BracketLeft", key: "[", label: "[" },
    { code: "BracketRight", key: "]", label: "]" },
    { code: "Escape", key: "Escape", label: "Esc" },
    { code: "Enter", key: "Enter", label: "Enter" },
    { code: "Delete", key: "Delete", label: "Delete" },
    { code: "Backspace", key: "Backspace", label: "Backspace" },
    { code: "Tab", key: "Tab", label: "Tab" },
    { code: "Space", key: " ", label: "Space" },
    { code: "PageUp", key: "PageUp", label: "PageUp" },
    { code: "PageDown", key: "PageDown", label: "PageDown" },
    { code: "Home", key: "Home", label: "Home" },
    { code: "End", key: "End", label: "End" },
    { code: "ArrowUp", key: "ArrowUp", label: "↑ Up" },
    { code: "ArrowDown", key: "ArrowDown", label: "↓ Down" },
    { code: "ArrowLeft", key: "ArrowLeft", label: "← Left" },
    { code: "ArrowRight", key: "ArrowRight", label: "→ Right" },
    { code: "F1", key: "F1", label: "F1" },
    { code: "F2", key: "F2", label: "F2" },
    { code: "F3", key: "F3", label: "F3" },
    { code: "F4", key: "F4", label: "F4" },
    { code: "F5", key: "F5", label: "F5" },
    { code: "F6", key: "F6", label: "F6" },
    { code: "F7", key: "F7", label: "F7" },
    { code: "F8", key: "F8", label: "F8" },
    { code: "F9", key: "F9", label: "F9" },
    { code: "F10", key: "F10", label: "F10" },
    { code: "F11", key: "F11", label: "F11" },
    { code: "F12", key: "F12", label: "F12" },
    { code: "AltLeft", key: "Alt", label: "Alt" },
    { code: "ControlLeft", key: "Control", label: "Ctrl" },
    { code: "ShiftLeft", key: "Shift", label: "Shift" },
    { code: "MetaLeft", key: "Meta", label: "Win" },
];

const SHORTCUT_KEY_MAP: Map<string, ShortcutKeyOption> = new Map();
for (let i = 0; i < SHORTCUT_KEY_OPTIONS.length; i++) {
    SHORTCUT_KEY_MAP.set(SHORTCUT_KEY_OPTIONS[i].code, SHORTCUT_KEY_OPTIONS[i]);
}

function keyLocationForCode(code: string): number {
    if (code === "ControlLeft" || code === "ShiftLeft" || code === "AltLeft" || code === "MetaLeft") return 1;
    if (code === "ControlRight" || code === "ShiftRight" || code === "AltRight" || code === "MetaRight") return 2;
    return 0;
}

function modifierKeyName(mod: ShortcutModifier): string {
    if (mod === "ControlLeft") return "Control";
    if (mod === "ShiftLeft") return "Shift";
    if (mod === "AltLeft") return "Alt";
    return "Meta";
}

function modifierDisplayName(mod: ShortcutModifier): string {
    if (mod === "ControlLeft") return "Ctrl";
    if (mod === "ShiftLeft") return "Shift";
    if (mod === "AltLeft") return "Alt";
    return "Win";
}

function codeDisplayName(code: string): string {
    let opt = SHORTCUT_KEY_MAP.get(code);
    return opt ? opt.label : code;
}

function formatShortcutAction(action: ShortcutAction): string {
    if (action.kind === "chord") {
        let parts = action.modifiers.map(modifierDisplayName);
        parts.push(codeDisplayName(action.code));
        return parts.join("+");
    }
    if (action.kind === "sequence") {
        return action.steps.map((s) => codeDisplayName(s.code)).join(" → ");
    }
    if (action.ctrl) {
        return action.dy > 0 ? "Ctrl+Wheel\u2191" : "Ctrl+Wheel\u2193";
    }
    return action.dy > 0 ? "Wheel\u2191" : "Wheel\u2193";
}

function getShortcutIconSvg(icon?: string): string {
    switch (icon) {
        case "undo":
            return `<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3 7v6h6"></path><path d="M21 17a9 9 0 0 0-9-9 9 9 0 0 0-6 2.3L3 13"></path></svg>`;
        case "redo":
            return `<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M21 7v6h-6"></path><path d="M3 17a9 9 0 0 1 9-9 9 9 0 0 1 6 2.3L21 13"></path></svg>`;
        case "zoom_in":
            return `<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="11" cy="11" r="7"></circle><line x1="21" y1="21" x2="16.65" y2="16.65"></line><line x1="11" y1="8" x2="11" y2="14"></line><line x1="8" y1="11" x2="14" y2="11"></line></svg>`;
        case "zoom_out":
            return `<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="11" cy="11" r="7"></circle><line x1="21" y1="21" x2="16.65" y2="16.65"></line><line x1="8" y1="11" x2="14" y2="11"></line></svg>`;
        case "lasso":
            return `<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" stroke-dasharray="3 2.5" aria-hidden="true"><ellipse cx="12" cy="10" rx="8" ry="6"></ellipse><path d="M12 16c0 3 2 5 5 5" stroke-dasharray="none"></path></svg>`;
        case "copy":
            return `<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="9" y="9" width="12" height="12" rx="2"></rect><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"></path></svg>`;
        case "paste":
            return `<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="8" y="2" width="8" height="4" rx="1"></rect><path d="M16 4h2a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2h2"></path></svg>`;
        case "cut":
            return `<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="6" cy="6" r="3"></circle><circle cx="6" cy="18" r="3"></circle><line x1="20" y1="4" x2="8.12" y2="15.88"></line><line x1="14.47" y1="14.48" x2="20" y2="20"></line><line x1="8.12" y1="8.12" x2="12" y2="12"></line></svg>`;
        case "delete":
            return `<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="3 6 5 6 21 6"></polyline><path d="M19 6l-1 14a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2L5 6"></path><path d="M10 11v6"></path><path d="M14 11v6"></path></svg>`;
        case "page_up":
            return `<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="18 15 12 9 6 15"></polyline></svg>`;
        case "page_down":
            return `<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="6 9 12 15 18 9"></polyline></svg>`;
        case "pen":
            return `<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M17 3a2.83 2.83 0 1 1 4 4L7.5 20.5 2 22l1.5-5.5Z"></path></svg>`;
        case "play":
            return `<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polygon points="6 4 20 12 6 20 6 4"></polygon></svg>`;
        case "save":
            return `<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M19 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h11l5 5v11a2 2 0 0 1-2 2Z"></path><polyline points="17 21 17 13 7 13 7 21"></polyline><polyline points="7 3 7 8 15 8"></polyline></svg>`;
        case "formula":
            return `<span class="shortcut-key-glyph">∑</span>`;
        case "text":
            return `<span class="shortcut-key-glyph">T</span>`;
        default:
            return "";
    }
}

const SHORTCUT_PRESETS: { [key: string]: ShortcutItem[] } = {
    minimal: [
        { id: "min_undo", label: "Undo", icon: "undo", action: { kind: "chord", modifiers: ["ControlLeft"], code: "KeyZ", key: "z" } },
        { id: "min_redo", label: "Redo", icon: "redo", action: { kind: "chord", modifiers: ["ControlLeft"], code: "KeyY", key: "y" } },
    ],
    onenote: [
        { id: "on_undo", label: "Undo", icon: "undo", action: { kind: "chord", modifiers: ["ControlLeft"], code: "KeyZ", key: "z" } },
        { id: "on_redo", label: "Redo", icon: "redo", action: { kind: "chord", modifiers: ["ControlLeft"], code: "KeyY", key: "y" } },
        { id: "on_zoom_in", label: "Zoom+", icon: "zoom_in", action: { kind: "wheel", dy: 120, ctrl: true } },
        { id: "on_zoom_out", label: "Zoom-", icon: "zoom_out", action: { kind: "wheel", dy: -120, ctrl: true } },
        { id: "on_lasso", label: "Lasso", icon: "lasso", action: { kind: "sequence", steps: [{ code: "AltLeft", key: "Alt" }, { code: "KeyD", key: "d" }, { code: "KeyL", key: "l" }], delayMs: 130 } },
        { id: "on_copy", label: "Copy", icon: "copy", action: { kind: "chord", modifiers: ["ControlLeft"], code: "KeyC", key: "c" } },
        { id: "on_paste", label: "Paste", icon: "paste", action: { kind: "chord", modifiers: ["ControlLeft"], code: "KeyV", key: "v" } },
        { id: "on_del", label: "Del", icon: "delete", action: { kind: "chord", modifiers: [], code: "Delete", key: "Delete" } },
        { id: "on_pgup", label: "PgUp", icon: "page_up", action: { kind: "chord", modifiers: [], code: "PageUp", key: "PageUp" } },
        { id: "on_pgdn", label: "PgDn", icon: "page_down", action: { kind: "chord", modifiers: [], code: "PageDown", key: "PageDown" } },
    ],
    office: [
        { id: "of_undo", label: "Undo", icon: "undo", action: { kind: "chord", modifiers: ["ControlLeft"], code: "KeyZ", key: "z" } },
        { id: "of_redo", label: "Redo", icon: "redo", action: { kind: "chord", modifiers: ["ControlLeft"], code: "KeyY", key: "y" } },
        { id: "of_zoom_in", label: "Zoom+", icon: "zoom_in", action: { kind: "wheel", dy: 120, ctrl: true } },
        { id: "of_zoom_out", label: "Zoom-", icon: "zoom_out", action: { kind: "wheel", dy: -120, ctrl: true } },
        { id: "of_pgup", label: "PgUp", icon: "page_up", action: { kind: "chord", modifiers: [], code: "PageUp", key: "PageUp" } },
        { id: "of_pgdn", label: "PgDn", icon: "page_down", action: { kind: "chord", modifiers: [], code: "PageDown", key: "PageDown" } },
        { id: "of_f5", label: "Slide", icon: "play", action: { kind: "chord", modifiers: [], code: "F5", key: "F5" } },
        { id: "of_pen", label: "Pen", icon: "pen", action: { kind: "chord", modifiers: ["ControlLeft"], code: "KeyP", key: "p" } },
        { id: "of_laser", label: "Laser", action: { kind: "chord", modifiers: ["ControlLeft"], code: "KeyL", key: "l" } },
        { id: "of_esc", label: "Esc", action: { kind: "chord", modifiers: [], code: "Escape", key: "Escape" } },
    ],
    general: [
        { id: "gn_undo", label: "Undo", icon: "undo", action: { kind: "chord", modifiers: ["ControlLeft"], code: "KeyZ", key: "z" } },
        { id: "gn_redo", label: "Redo", icon: "redo", action: { kind: "chord", modifiers: ["ControlLeft"], code: "KeyY", key: "y" } },
        { id: "gn_cut", label: "Cut", icon: "cut", action: { kind: "chord", modifiers: ["ControlLeft"], code: "KeyX", key: "x" } },
        { id: "gn_copy", label: "Copy", icon: "copy", action: { kind: "chord", modifiers: ["ControlLeft"], code: "KeyC", key: "c" } },
        { id: "gn_paste", label: "Paste", icon: "paste", action: { kind: "chord", modifiers: ["ControlLeft"], code: "KeyV", key: "v" } },
        { id: "gn_all", label: "All", action: { kind: "chord", modifiers: ["ControlLeft"], code: "KeyA", key: "a" } },
        { id: "gn_save", label: "Save", icon: "save", action: { kind: "chord", modifiers: ["ControlLeft"], code: "KeyS", key: "s" } },
        { id: "gn_del", label: "Del", icon: "delete", action: { kind: "chord", modifiers: [], code: "Delete", key: "Delete" } },
        { id: "gn_enter", label: "Enter", action: { kind: "chord", modifiers: [], code: "Enter", key: "Enter" } },
        { id: "gn_esc", label: "Esc", action: { kind: "chord", modifiers: [], code: "Escape", key: "Escape" } },
    ],
};

const QUICK_ADD_OFFICE_ITEMS: ShortcutItem[] = [
    { id: "qa_formula", label: "Eq", icon: "formula", action: { kind: "chord", modifiers: ["AltLeft"], code: "Equal", key: "=" } },
    { id: "qa_qat1", label: "Pen 1", icon: "pen", action: { kind: "chord", modifiers: ["AltLeft"], code: "Digit1", key: "1" } },
    { id: "qa_qat2", label: "Pen 2", icon: "pen", action: { kind: "chord", modifiers: ["AltLeft"], code: "Digit2", key: "2" } },
    { id: "qa_qat3", label: "Pen 3", icon: "pen", action: { kind: "chord", modifiers: ["AltLeft"], code: "Digit3", key: "3" } },
    { id: "qa_type", label: "Type", icon: "text", action: { kind: "sequence", steps: [{ code: "AltLeft", key: "Alt" }, { code: "KeyD", key: "d" }, { code: "KeyT", key: "t" }], delayMs: 130 } },
    { id: "qa_lasso", label: "Lasso", icon: "lasso", action: { kind: "sequence", steps: [{ code: "AltLeft", key: "Alt" }, { code: "KeyD", key: "d" }, { code: "KeyL", key: "l" }], delayMs: 130 } },
    { id: "qa_snip", label: "Snip", action: { kind: "chord", modifiers: ["MetaLeft", "ShiftLeft"], code: "KeyS", key: "s" } },
    { id: "qa_save", label: "Save", icon: "save", action: { kind: "chord", modifiers: ["ControlLeft"], code: "KeyS", key: "s" } },
    { id: "qa_all", label: "All", action: { kind: "chord", modifiers: ["ControlLeft"], code: "KeyA", key: "a" } },
    { id: "qa_cut", label: "Cut", icon: "cut", action: { kind: "chord", modifiers: ["ControlLeft"], code: "KeyX", key: "x" } },
    { id: "qa_new_page", label: "NewPg", action: { kind: "chord", modifiers: ["ControlLeft"], code: "KeyN", key: "n" } },
    { id: "qa_ppt_pen", label: "PPTPen", icon: "pen", action: { kind: "chord", modifiers: ["ControlLeft"], code: "KeyP", key: "p" } },
    { id: "qa_ppt_laser", label: "Laser", action: { kind: "chord", modifiers: ["ControlLeft"], code: "KeyL", key: "l" } },
    { id: "qa_esc", label: "Esc", action: { kind: "chord", modifiers: [], code: "Escape", key: "Escape" } },
];

function cloneShortcutItems(items: ShortcutItem[]): ShortcutItem[] {
    return JSON.parse(JSON.stringify(items));
}

class ShortcutManager {
    webSocket: WebSocket;
    dockEl: HTMLElement | null;
    listEl: HTMLElement | null;
    collapseBtn: HTMLElement | null;
    eraserBtn: HTMLElement | null;
    editBtn: HTMLElement | null;
    modalEl: HTMLElement | null;
    editorListEl: HTMLElement | null;
    quickChipsEl: HTMLElement | null;
    formTitleEl: HTMLElement | null;
    labelInput: HTMLInputElement | null;
    typeSelect: HTMLSelectElement | null;
    chordFieldsEl: HTMLElement | null;
    seqFieldsEl: HTMLElement | null;
    wheelFieldsEl: HTMLElement | null;
    modCtrl: HTMLInputElement | null;
    modShift: HTMLInputElement | null;
    modAlt: HTMLInputElement | null;
    modMeta: HTMLInputElement | null;
    keySelect: HTMLSelectElement | null;
    seqSelects: (HTMLSelectElement | null)[] = [];
    wheelSelect: HTMLSelectElement | null;
    saveBtn: HTMLButtonElement | null;
    cancelBtn: HTMLButtonElement | null;

    items: ShortcutItem[] = [];
    editingIndex: number = -1;
    seqRunning: boolean = false;
    seqTimers: any[] = [];

    constructor(webSocket: WebSocket) {
        this.webSocket = webSocket;
        this.dockEl = document.getElementById("shortcut_dock");
        this.listEl = document.getElementById("shortcut_list");
        this.collapseBtn = document.getElementById("btn_shortcut_collapse");
        this.eraserBtn = document.getElementById("btn_soft_eraser");
        this.editBtn = document.getElementById("btn_shortcut_edit");
        this.modalEl = document.getElementById("shortcut_modal");
        this.editorListEl = document.getElementById("shortcut_editor_list");
        this.quickChipsEl = document.getElementById("shortcut_quick_chips");
        this.formTitleEl = document.getElementById("sc_form_title");
        this.labelInput = document.getElementById("sc_label") as HTMLInputElement;
        this.typeSelect = document.getElementById("sc_type") as HTMLSelectElement;
        this.chordFieldsEl = document.getElementById("sc_chord_fields");
        this.seqFieldsEl = document.getElementById("sc_seq_fields");
        this.wheelFieldsEl = document.getElementById("sc_wheel_fields");
        this.modCtrl = document.getElementById("sc_mod_ctrl") as HTMLInputElement;
        this.modShift = document.getElementById("sc_mod_shift") as HTMLInputElement;
        this.modAlt = document.getElementById("sc_mod_alt") as HTMLInputElement;
        this.modMeta = document.getElementById("sc_mod_meta") as HTMLInputElement;
        this.keySelect = document.getElementById("sc_key_code") as HTMLSelectElement;
        this.seqSelects = [
            document.getElementById("sc_seq_1") as HTMLSelectElement,
            document.getElementById("sc_seq_2") as HTMLSelectElement,
            document.getElementById("sc_seq_3") as HTMLSelectElement,
            document.getElementById("sc_seq_4") as HTMLSelectElement,
        ];
        this.wheelSelect = document.getElementById("sc_wheel_action") as HTMLSelectElement;
        this.saveBtn = document.getElementById("btn_sc_save") as HTMLButtonElement;
        this.cancelBtn = document.getElementById("btn_sc_cancel") as HTMLButtonElement;

        this.populateKeySelects();
        this.items = this.loadItems();
        this.bindEvents();
        this.renderDock();
        this.renderQuickChips();
        this.syncDockState();
    }

    populateKeySelects() {
        const fill = (sel: HTMLSelectElement | null, includeNone: boolean, defaultCode?: string) => {
            if (!sel) return;
            sel.innerHTML = "";
            if (includeNone) {
                let noneOpt = document.createElement("option");
                noneOpt.value = "";
                noneOpt.textContent = "(None)";
                sel.appendChild(noneOpt);
            }
            for (let i = 0; i < SHORTCUT_KEY_OPTIONS.length; i++) {
                let opt = SHORTCUT_KEY_OPTIONS[i];
                let el = document.createElement("option");
                el.value = opt.code;
                el.textContent = opt.label;
                sel.appendChild(el);
            }
            if (defaultCode) {
                sel.value = defaultCode;
            }
        };
        fill(this.keySelect, false, "KeyZ");
        fill(this.seqSelects[0], false, "AltLeft");
        fill(this.seqSelects[1], false, "KeyD");
        fill(this.seqSelects[2], true, "KeyL");
        fill(this.seqSelects[3], true, "");
    }

    bindFastTap(el: HTMLElement | null, handler: () => void, allowScroll: boolean) {
        if (!el) return;
        let trackedId: number | null = null;
        let startX = 0;
        let startY = 0;

        el.addEventListener("pointerdown", (e: PointerEvent) => {
            if (e.pointerType === "mouse" && e.button !== 0) return;
            e.stopPropagation();
            const listScrolls = allowScroll && this.listEl && (this.listEl.scrollHeight > this.listEl.clientHeight + 2);
            if (!listScrolls) {
                e.preventDefault();
                trackedId = null;
                handler();
            } else {
                trackedId = e.pointerId;
                startX = e.clientX;
                startY = e.clientY;
            }
        });

        if (allowScroll) {
            el.addEventListener("pointerup", (e: PointerEvent) => {
                if (trackedId === null || e.pointerId !== trackedId) return;
                trackedId = null;
                e.stopPropagation();
                if (Math.hypot(e.clientX - startX, e.clientY - startY) < 16) {
                    handler();
                }
            });
            el.addEventListener("pointercancel", (e: PointerEvent) => {
                if (e.pointerId === trackedId) trackedId = null;
            });
        }

        // Keyboard accessibility without double-firing on pointer taps
        el.addEventListener("keydown", (e: KeyboardEvent) => {
            if (e.key === "Enter" || e.key === " ") {
                e.preventDefault();
                handler();
            }
        });
    }

    bindEvents() {
        // Prevent dock touches/clicks from leaking to canvas
        if (this.dockEl) {
            this.dockEl.addEventListener("pointerdown", (e) => e.stopPropagation());
            this.dockEl.addEventListener("pointermove", (e) => e.stopPropagation());
            this.dockEl.addEventListener("contextmenu", (e) => e.preventDefault());
        }

        this.bindFastTap(this.collapseBtn, () => {
            if (settings) {
                settings.shortcutBarCollapsed = !settings.shortcutBarCollapsed;
                settings.save_settings();
            }
            this.syncDockState();
        }, false);

        this.bindFastTap(this.eraserBtn, () => {
            if (pointerHandler) {
                pointerHandler.toggleSoftEraser();
            }
        }, false);

        this.bindFastTap(this.editBtn, () => this.openModal(), false);

        let btnClose = document.getElementById("btn_close_shortcut_modal");
        if (btnClose) {
            btnClose.onclick = () => this.closeModal();
        }

        if (this.modalEl) {
            this.modalEl.addEventListener("pointerdown", (e) => e.stopPropagation());
            this.modalEl.onclick = (e) => {
                if (e.target === this.modalEl) {
                    this.closeModal();
                }
            };
        }

        let btnPresetMinimal = document.getElementById("btn_preset_minimal");
        if (btnPresetMinimal) btnPresetMinimal.onclick = () => this.applyPreset("minimal");
        let btnPresetOnenote = document.getElementById("btn_preset_onenote");
        if (btnPresetOnenote) btnPresetOnenote.onclick = () => this.applyPreset("onenote");
        let btnPresetOffice = document.getElementById("btn_preset_office");
        if (btnPresetOffice) btnPresetOffice.onclick = () => this.applyPreset("office");
        let btnPresetGeneral = document.getElementById("btn_preset_general");
        if (btnPresetGeneral) btnPresetGeneral.onclick = () => this.applyPreset("general");

        if (this.typeSelect) {
            this.typeSelect.onchange = () => this.syncFormTypeVisibility();
        }

        if (this.saveBtn) {
            this.saveBtn.onclick = () => this.saveFormItem();
        }

        if (this.cancelBtn) {
            this.cancelBtn.onclick = () => this.resetForm();
        }
    }

    syncDockState() {
        if (!this.dockEl) return;
        let enabled = settings ? settings.shortcutBarEnabled : true;
        let collapsed = settings ? settings.shortcutBarCollapsed : false;
        this.dockEl.classList.toggle("hide", !enabled);
        this.dockEl.classList.toggle("collapsed", collapsed);
        if (this.collapseBtn) {
            this.collapseBtn.setAttribute("aria-expanded", collapsed ? "false" : "true");
            this.collapseBtn.title = collapsed ? "Expand Shortcut Bar" : "Collapse Shortcut Bar";
        }
    }

    loadItems(): ShortcutItem[] {
        let raw = localStorage.getItem(SHORTCUTS_STORAGE_KEY);
        if (raw) {
            try {
                let parsed = JSON.parse(raw);
                if (Array.isArray(parsed) && parsed.length > 0) {
                    let valid = parsed.filter((it) => it && typeof it.label === "string" && it.action && typeof it.action.kind === "string");
                    if (valid.length > 0) {
                        return valid;
                    }
                }
            } catch (_) {}
        }
        // Migrate older v2 / v1 entries:
        // If it matches the unmodified legacy 10-item OneNote default (on_undo..on_pgdn),
        // switch cleanly to the new minimal default (Undo, Redo alongside pinned Eraser).
        const oldOneNoteIds = [
            "on_undo", "on_redo", "on_zoom_in", "on_zoom_out", "on_lasso",
            "on_copy", "on_paste", "on_del", "on_pgup", "on_pgdn",
        ];
        const isLegacyDefault = (arr: any[]): boolean => {
            if (arr.length !== oldOneNoteIds.length) return false;
            for (let i = 0; i < oldOneNoteIds.length; i++) {
                if (!arr[i] || arr[i].id !== oldOneNoteIds[i]) return false;
            }
            return true;
        };
        const legacyKeys = [PREV_SHORTCUTS_STORAGE_KEY, LEGACY_SHORTCUTS_STORAGE_KEY];
        for (let k = 0; k < legacyKeys.length; k++) {
            let legacyRaw = localStorage.getItem(legacyKeys[k]);
            if (!legacyRaw) continue;
            try {
                let parsed = JSON.parse(legacyRaw);
                if (!Array.isArray(parsed) || parsed.length === 0) continue;
                if (isLegacyDefault(parsed)) {
                    let minimal = cloneShortcutItems(SHORTCUT_PRESETS.minimal);
                    try {
                        localStorage.setItem(SHORTCUTS_STORAGE_KEY, JSON.stringify(minimal));
                    } catch (_) {}
                    return minimal;
                }
                let migrated: ShortcutItem[] = [];
                for (let i = 0; i < parsed.length; i++) {
                    let it = parsed[i];
                    if (!it || typeof it.label !== "string" || !it.action || typeof it.action.kind !== "string") continue;
                    let translated = LEGACY_LABEL_TRANSLATIONS[it.label];
                    let label = translated !== undefined ? translated : it.label;
                    let action: ShortcutAction = it.action;
                    if (action.kind === "sequence" && (!action.delayMs || action.delayMs < 110)) {
                        action = { kind: "sequence", steps: action.steps, delayMs: 130 };
                    }
                    migrated.push({ id: it.id || `sc_${i}`, label, icon: it.icon, action });
                }
                if (migrated.length > 0) {
                    try {
                        localStorage.setItem(SHORTCUTS_STORAGE_KEY, JSON.stringify(migrated));
                    } catch (_) {}
                    return migrated;
                }
            } catch (_) {}
        }
        return cloneShortcutItems(SHORTCUT_PRESETS.minimal);
    }

    saveItems() {
        try {
            localStorage.setItem(SHORTCUTS_STORAGE_KEY, JSON.stringify(this.items));
        } catch (_) {}
    }

    applyPreset(name: string) {
        let preset = SHORTCUT_PRESETS[name];
        if (!preset) return;
        this.items = cloneShortcutItems(preset);
        this.saveItems();
        this.resetForm();
        this.renderDock();
        this.renderEditorList();
    }

    clearSequenceTimers() {
        for (let i = 0; i < this.seqTimers.length; i++) {
            clearTimeout(this.seqTimers[i]);
        }
        this.seqTimers.length = 0;
        this.seqRunning = false;
    }

    sendKey(eventType: "down" | "up", code: string, key: string) {
        if (!this.webSocket || this.webSocket.readyState !== WebSocket.OPEN) return;
        this.webSocket.send(JSON.stringify({
            KeyboardEvent: {
                event_type: eventType,
                code,
                key,
                location: keyLocationForCode(code),
                alt: false,
                ctrl: false,
                shift: false,
                meta: false,
            },
        }));
    }

    sendWheel(dy: number) {
        if (!this.webSocket || this.webSocket.readyState !== WebSocket.OPEN) return;
        this.webSocket.send(JSON.stringify({
            WheelEvent: {
                dx: 0,
                dy,
                timestamp: Math.round(performance.now()),
            },
        }));
    }

    execute(item: ShortcutItem, btnEl?: HTMLElement) {
        if (!this.webSocket || this.webSocket.readyState !== WebSocket.OPEN) return;
        if (btnEl) {
            btnEl.classList.add("pressed");
            setTimeout(() => btnEl.classList.remove("pressed"), 140);
        }

        let act = item.action;
        if (act.kind === "chord") {
            let mods = act.modifiers || [];
            for (let i = 0; i < mods.length; i++) {
                this.sendKey("down", mods[i], modifierKeyName(mods[i]));
            }
            this.sendKey("down", act.code, act.key);
            this.sendKey("up", act.code, act.key);
            for (let i = mods.length - 1; i >= 0; i--) {
                this.sendKey("up", mods[i], modifierKeyName(mods[i]));
            }
        } else if (act.kind === "wheel") {
            if (act.ctrl) {
                this.sendKey("down", "ControlLeft", "Control");
            }
            this.sendWheel(act.dy);
            if (act.ctrl) {
                this.sendKey("up", "ControlLeft", "Control");
            }
        } else if (act.kind === "sequence") {
            if (this.seqRunning || !act.steps || act.steps.length === 0) return;
            this.seqRunning = true;
            // Hold each key briefly (30ms) and leave ample gap (default 130ms) between steps
            // so Office/OneNote reliably renders Ribbon KeyTips & switches tabs before the next key.
            let holdMs = 30;
            let stepInterval = Math.max(90, Math.min(350, act.delayMs || 130));
            let stride = holdMs + stepInterval;
            for (let i = 0; i < act.steps.length; i++) {
                let step = act.steps[i];
                let startAt = i * stride;
                let tDown = setTimeout(() => {
                    this.sendKey("down", step.code, step.key);
                }, startAt);
                let tUp = setTimeout(() => {
                    this.sendKey("up", step.code, step.key);
                }, startAt + holdMs);
                this.seqTimers.push(tDown, tUp);
            }
            let totalMs = (act.steps.length - 1) * stride + holdMs + 30;
            let tDone = setTimeout(() => {
                this.seqRunning = false;
                this.seqTimers.length = 0;
            }, totalMs);
            this.seqTimers.push(tDone);
        }
    }

    renderDock() {
        if (!this.listEl) return;
        this.listEl.innerHTML = "";
        for (let i = 0; i < this.items.length; i++) {
            let item = this.items[i];
            let btn = document.createElement("button");
            btn.type = "button";
            btn.className = "shortcut-btn";
            let bindingText = formatShortcutAction(item.action);
            btn.title = `${item.label} (${bindingText})`;
            btn.setAttribute("aria-label", `${item.label} ${bindingText}`);
            let iconHtml = getShortcutIconSvg(item.icon);
            if (iconHtml) {
                btn.innerHTML = `${iconHtml}<span class="shortcut-label"></span>`;
            } else {
                btn.innerHTML = `<span class="shortcut-label"></span>`;
            }
            let lbl = btn.querySelector(".shortcut-label");
            if (lbl) lbl.textContent = item.label;
            this.bindFastTap(btn, () => this.execute(item, btn), true);
            this.listEl.appendChild(btn);
        }
    }

    renderQuickChips() {
        if (!this.quickChipsEl) return;
        this.quickChipsEl.innerHTML = "";
        for (let i = 0; i < QUICK_ADD_OFFICE_ITEMS.length; i++) {
            let tmpl = QUICK_ADD_OFFICE_ITEMS[i];
            let chip = document.createElement("button");
            chip.type = "button";
            chip.className = "quick-chip";
            chip.textContent = `+ ${tmpl.label} (${formatShortcutAction(tmpl.action)})`;
            chip.onclick = () => {
                let copy: ShortcutItem = JSON.parse(JSON.stringify(tmpl));
                copy.id = `sc_${Date.now()}_${Math.floor(Math.random() * 1000)}`;
                this.items.push(copy);
                this.saveItems();
                this.renderDock();
                this.renderEditorList();
            };
            this.quickChipsEl.appendChild(chip);
        }
    }

    renderEditorList() {
        if (!this.editorListEl) return;
        this.editorListEl.innerHTML = "";
        if (this.items.length === 0) {
            let empty = document.createElement("div");
            empty.style.fontSize = "12px";
            empty.style.opacity = "0.7";
            empty.textContent = "No shortcuts configured. Add one below or pick a preset.";
            this.editorListEl.appendChild(empty);
            return;
        }
        for (let i = 0; i < this.items.length; i++) {
            let item = this.items[i];
            let row = document.createElement("div");
            row.className = "sc-editor-row";

            let lbl = document.createElement("span");
            lbl.className = "sc-editor-label";
            lbl.textContent = item.label;

            let bind = document.createElement("span");
            bind.className = "sc-editor-binding";
            bind.textContent = formatShortcutAction(item.action);

            let actions = document.createElement("div");
            actions.className = "sc-row-actions";

            let btnUp = document.createElement("button");
            btnUp.type = "button";
            btnUp.className = "sc-mini-btn";
            btnUp.textContent = "↑";
            btnUp.disabled = i === 0;
            btnUp.onclick = () => this.moveItem(i, -1);

            let btnDown = document.createElement("button");
            btnDown.type = "button";
            btnDown.className = "sc-mini-btn";
            btnDown.textContent = "↓";
            btnDown.disabled = i === this.items.length - 1;
            btnDown.onclick = () => this.moveItem(i, 1);

            let btnEdit = document.createElement("button");
            btnEdit.type = "button";
            btnEdit.className = "sc-mini-btn";
            btnEdit.textContent = "Edit";
            btnEdit.onclick = () => this.startEdit(i);

            let btnDel = document.createElement("button");
            btnDel.type = "button";
            btnDel.className = "sc-mini-btn danger";
            btnDel.textContent = "Del";
            btnDel.onclick = () => this.deleteItem(i);

            actions.appendChild(btnUp);
            actions.appendChild(btnDown);
            actions.appendChild(btnEdit);
            actions.appendChild(btnDel);

            row.appendChild(lbl);
            row.appendChild(bind);
            row.appendChild(actions);
            this.editorListEl.appendChild(row);
        }
    }

    moveItem(index: number, delta: number) {
        let target = index + delta;
        if (target < 0 || target >= this.items.length) return;
        let tmp = this.items[index];
        this.items[index] = this.items[target];
        this.items[target] = tmp;
        if (this.editingIndex === index) this.editingIndex = target;
        else if (this.editingIndex === target) this.editingIndex = index;
        this.saveItems();
        this.renderDock();
        this.renderEditorList();
    }

    deleteItem(index: number) {
        if (index < 0 || index >= this.items.length) return;
        this.items.splice(index, 1);
        if (this.editingIndex === index) {
            this.resetForm();
        } else if (this.editingIndex > index) {
            this.editingIndex--;
        }
        this.saveItems();
        this.renderDock();
        this.renderEditorList();
    }

    syncFormTypeVisibility() {
        let t = this.typeSelect ? this.typeSelect.value : "chord";
        if (this.chordFieldsEl) this.chordFieldsEl.classList.toggle("hide", t !== "chord");
        if (this.seqFieldsEl) this.seqFieldsEl.classList.toggle("hide", t !== "sequence");
        if (this.wheelFieldsEl) this.wheelFieldsEl.classList.toggle("hide", t !== "wheel");
    }

    startEdit(index: number) {
        let item = this.items[index];
        if (!item) return;
        this.editingIndex = index;
        if (this.formTitleEl) this.formTitleEl.textContent = `Edit Shortcut: ${item.label}`;
        if (this.saveBtn) this.saveBtn.textContent = "Save Changes";
        if (this.cancelBtn) this.cancelBtn.classList.remove("hide");
        if (this.labelInput) this.labelInput.value = item.label;
        if (this.typeSelect) this.typeSelect.value = item.action.kind;
        this.syncFormTypeVisibility();

        if (item.action.kind === "chord") {
            let mods = item.action.modifiers || [];
            if (this.modCtrl) this.modCtrl.checked = mods.indexOf("ControlLeft") >= 0;
            if (this.modShift) this.modShift.checked = mods.indexOf("ShiftLeft") >= 0;
            if (this.modAlt) this.modAlt.checked = mods.indexOf("AltLeft") >= 0;
            if (this.modMeta) this.modMeta.checked = mods.indexOf("MetaLeft") >= 0;
            if (this.keySelect) this.keySelect.value = item.action.code;
        } else if (item.action.kind === "sequence") {
            for (let i = 0; i < 4; i++) {
                let sel = this.seqSelects[i];
                if (sel) {
                    sel.value = item.action.steps[i] ? item.action.steps[i].code : "";
                }
            }
        } else if (item.action.kind === "wheel" && this.wheelSelect) {
            if (item.action.ctrl && item.action.dy > 0) this.wheelSelect.value = "zoom_in";
            else if (item.action.ctrl && item.action.dy < 0) this.wheelSelect.value = "zoom_out";
            else if (item.action.dy > 0) this.wheelSelect.value = "scroll_up";
            else this.wheelSelect.value = "scroll_down";
        }
    }

    resetForm() {
        this.editingIndex = -1;
        if (this.formTitleEl) this.formTitleEl.textContent = "Add Custom Shortcut";
        if (this.saveBtn) this.saveBtn.textContent = "Add Shortcut";
        if (this.cancelBtn) this.cancelBtn.classList.add("hide");
        if (this.labelInput) this.labelInput.value = "";
        if (this.typeSelect) this.typeSelect.value = "chord";
        if (this.modCtrl) this.modCtrl.checked = true;
        if (this.modShift) this.modShift.checked = false;
        if (this.modAlt) this.modAlt.checked = false;
        if (this.modMeta) this.modMeta.checked = false;
        if (this.keySelect) this.keySelect.value = "KeyZ";
        this.syncFormTypeVisibility();
    }

    saveFormItem() {
        let kind = this.typeSelect ? this.typeSelect.value : "chord";
        let action: ShortcutAction;
        let icon: string | undefined = undefined;

        if (kind === "chord") {
            let mods: ShortcutModifier[] = [];
            if (this.modCtrl && this.modCtrl.checked) mods.push("ControlLeft");
            if (this.modShift && this.modShift.checked) mods.push("ShiftLeft");
            if (this.modAlt && this.modAlt.checked) mods.push("AltLeft");
            if (this.modMeta && this.modMeta.checked) mods.push("MetaLeft");
            let code = this.keySelect ? this.keySelect.value : "KeyZ";
            let opt = SHORTCUT_KEY_MAP.get(code);
            action = { kind: "chord", modifiers: mods, code, key: opt ? opt.key : code };
        } else if (kind === "sequence") {
            let steps: ShortcutKeyStep[] = [];
            for (let i = 0; i < 4; i++) {
                let sel = this.seqSelects[i];
                if (sel && sel.value) {
                    let opt = SHORTCUT_KEY_MAP.get(sel.value);
                    steps.push({ code: sel.value, key: opt ? opt.key : sel.value });
                }
            }
            if (steps.length === 0) return;
            action = { kind: "sequence", steps, delayMs: 130 };
        } else {
            let wv = this.wheelSelect ? this.wheelSelect.value : "zoom_in";
            if (wv === "zoom_in") {
                action = { kind: "wheel", dy: 120, ctrl: true };
                icon = "zoom_in";
            } else if (wv === "zoom_out") {
                action = { kind: "wheel", dy: -120, ctrl: true };
                icon = "zoom_out";
            } else if (wv === "scroll_up") {
                action = { kind: "wheel", dy: 120, ctrl: false };
                icon = "page_up";
            } else {
                action = { kind: "wheel", dy: -120, ctrl: false };
                icon = "page_down";
            }
        }

        let label = this.labelInput ? this.labelInput.value.trim() : "";
        if (!label) {
            label = formatShortcutAction(action).slice(0, 6);
        }

        if (this.editingIndex >= 0 && this.editingIndex < this.items.length) {
            let existing = this.items[this.editingIndex];
            this.items[this.editingIndex] = {
                id: existing.id,
                label,
                icon: icon !== undefined ? icon : existing.icon,
                action,
            };
        } else {
            this.items.push({
                id: `sc_${Date.now()}_${Math.floor(Math.random() * 1000)}`,
                label,
                icon,
                action,
            });
        }

        this.saveItems();
        this.resetForm();
        this.renderDock();
        this.renderEditorList();
    }

    openModal() {
        if (!this.modalEl) return;
        this.resetForm();
        this.renderEditorList();
        this.modalEl.classList.remove("hide");
    }

    closeModal() {
        if (!this.modalEl) return;
        this.modalEl.classList.add("hide");
    }
}

let settings: Settings;
let hudOverlay: HudOverlay;
let tabletEngine: TabletEngine;
let pointerHandler: PointerHandler;
let shortcutManager: ShortcutManager;
const screenWakeLock = new ScreenWakeLock();
let activeWs: WebSocket | null = null;
let reconnectTimer: any = null;
let reconnectDelayMs: number = 2000;
let reconnectAttempts: number = 0;
let reconnectPaused: boolean = false;
const MAX_AUTO_RECONNECT_ATTEMPTS = 5;

function retryConnect(shortBudget: boolean) {
    reconnectPaused = false;
    reconnectDelayMs = 2000;
    reconnectAttempts = shortBudget ? MAX_AUTO_RECONNECT_ATTEMPTS - 1 : 0;
    if (!activeWs || activeWs.readyState === WebSocket.CLOSED) {
        init();
    }
}

function init() {
    if (!hudOverlay) {
        hudOverlay = new HudOverlay();
    }
    if (reconnectTimer) {
        clearTimeout(reconnectTimer);
        reconnectTimer = null;
    }
    if (document.visibilityState === "hidden") {
        return;
    }
    if (activeWs && (activeWs.readyState === WebSocket.OPEN || activeWs.readyState === WebSocket.CONNECTING)) {
        return;
    }

    let wsUri = `${location.protocol === "https:" ? "wss:" : "ws:"}//${location.host}/ws${location.search}`;
    let ws = new WebSocket(wsUri);
    ws.binaryType = "arraybuffer";
    activeWs = ws;

    ws.onopen = () => {
        reconnectDelayMs = 2000;
        reconnectAttempts = 0;
        reconnectPaused = false;
        log(LogLevel.INFO, "Connected to Weylus tablet server");
        if (!settings) {
            settings = new Settings(ws);
        } else {
            settings.webSocket = ws;
        }

        if (!tabletEngine) {
            let canvas = document.getElementById("tablet_canvas") as HTMLCanvasElement;
            tabletEngine = new TabletEngine(canvas);
        }

        if (!pointerHandler) {
            pointerHandler = new PointerHandler(ws, hudOverlay);
        } else {
            pointerHandler.webSocket = ws;
        }

        if (!shortcutManager) {
            shortcutManager = new ShortcutManager(ws);
        } else {
            shortcutManager.webSocket = ws;
            shortcutManager.clearSequenceTimers();
            shortcutManager.syncDockState();
        }

        hudOverlay.setDisconnected(false);
        if (pointerHandler.softEraser) {
            hudOverlay.applyStateBadge("eraser");
        }
        screenWakeLock.setActive(true);
        ws.send('"GetCapturableList"');
    };

    ws.onmessage = (e) => {
        if (typeof e.data !== "string") return;
        try {
            let msg = JSON.parse(e.data);
            if (msg.CapturableList) {
                let select = document.getElementById("window") as HTMLSelectElement;
                if (!select) return;
                select.innerHTML = "";
                let savedId = localStorage.getItem("weylus_saved_capturable_id");
                let matchedIdx = -1;
                msg.CapturableList.forEach((name: string, idx: number) => {
                    let opt = document.createElement("option");
                    opt.value = idx.toString();
                    opt.textContent = name;
                    select.appendChild(opt);
                    if (savedId !== null && idx.toString() === savedId) {
                        matchedIdx = idx;
                    }
                });
                if (matchedIdx >= 0) {
                    select.selectedIndex = matchedIdx;
                } else {
                    select.selectedIndex = 0;
                }
                settings.updateTargetMonitorAspect();
                settings.send_server_config();
            } else if (msg.ConfigOk) {
                log(LogLevel.DEBUG, "Server config confirmed");
            } else if (msg.Error) {
                log(LogLevel.ERROR, `Server error: ${msg.Error}`);
            }
        } catch (_) {}
    };

    ws.onerror = () => {
        log(LogLevel.WARN, "WebSocket error encountered");
    };

    ws.onclose = () => {
        activeWs = null;
        if (pointerHandler) {
            pointerHandler.stopContactHeartbeat();
            pointerHandler.activeContactPointerId = null;
            pointerHandler.activeZeroContactStreak = 0;
            pointerHandler.activeZeroContactSinceMs = 0;
            pointerHandler.strokeFilter.reset();
            pointerHandler.lastCoalescedBatchEndTs = 0;
            pointerHandler.setDrawingUi(false);
        }
        if (shortcutManager) {
            shortcutManager.clearSequenceTimers();
        }
        if (hudOverlay) {
            hudOverlay.setDisconnected(true);
        }
        if (document.visibilityState === "hidden") {
            return;
        }
        if (reconnectAttempts >= MAX_AUTO_RECONNECT_ATTEMPTS) {
            reconnectPaused = true;
            screenWakeLock.setActive(false);
            log(LogLevel.WARN, "WebSocket disconnected. Auto-reconnect paused; tap screen or return to foreground to retry.");
            return;
        }
        reconnectAttempts++;
        let delay = reconnectDelayMs;
        reconnectDelayMs = Math.min(15000, reconnectDelayMs * 2);
        log(LogLevel.WARN, `WebSocket disconnected. Reconnecting in ${(delay / 1000).toFixed(0)}s (${reconnectAttempts}/${MAX_AUTO_RECONNECT_ATTEMPTS})...`);
        reconnectTimer = setTimeout(() => init(), delay);
    };
}

document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "hidden") {
        if (pointerHandler && pointerHandler.activeContactPointerId !== null) {
            pointerHandler.releaseActiveContact(PointerEventCode.CANCEL);
        }
        if (reconnectTimer) {
            clearTimeout(reconnectTimer);
            reconnectTimer = null;
        }
        screenWakeLock.onPageHidden();
    } else if (document.visibilityState === "visible") {
        retryConnect(false);
        screenWakeLock.onPageVisible("visibilitychange");
    }
});

window.addEventListener("pagehide", () => {
    screenWakeLock.onPageHidden();
});

window.addEventListener("pageshow", () => {
    if (document.visibilityState === "visible") {
        retryConnect(false);
        screenWakeLock.onPageVisible("pageshow");
    }
});

window.addEventListener("focus", () => {
    screenWakeLock.onPageVisible("focus");
});

document.addEventListener("fullscreenchange", () => {
    screenWakeLock.onPageVisible("fullscreenchange");
});

document.addEventListener("webkitfullscreenchange", () => {
    screenWakeLock.onPageVisible("fullscreenchange");
});

window.addEventListener("online", () => {
    if (document.visibilityState === "visible") {
        retryConnect(false);
    }
});

window.addEventListener("pointerdown", () => {
    if (reconnectPaused && document.visibilityState === "visible") {
        retryConnect(true);
    }
    screenWakeLock.onUserGesture();
}, { passive: true, capture: true });

window.addEventListener("pointerup", () => {
    screenWakeLock.onUserGesture();
}, { passive: true, capture: true });

window.addEventListener("touchend", () => {
    screenWakeLock.onUserGesture();
}, { passive: true, capture: true });

window.addEventListener("click", () => {
    screenWakeLock.onUserGesture();
}, { passive: true, capture: true });

window.addEventListener("keydown", (e: KeyboardEvent) => {
    if (e.key !== "Escape") {
        screenWakeLock.onUserGesture();
    }
}, { passive: true, capture: true });

// Prevent iPadOS / Safari pinch-to-zoom and double-tap-to-zoom across the app
document.addEventListener("gesturestart", (e) => e.preventDefault(), { passive: false });
document.addEventListener("gesturechange", (e) => e.preventDefault(), { passive: false });
document.addEventListener("dblclick", (e) => e.preventDefault(), { passive: false });

let lastTouchEndMs = 0;
document.addEventListener("touchend", (e) => {
    let now = Date.now();
    if (now - lastTouchEndMs <= 320) {
        let target = e.target as HTMLElement | null;
        let inMain = !!(target && target.closest("#main"));
        let isInteractiveControl = !!(
            target &&
            !target.closest("#shortcut_dock") &&
            target.closest("input, select, textarea, option, button, label, a")
        );
        if (inMain || !isInteractiveControl) {
            e.preventDefault();
        }
    }
    lastTouchEndMs = now;
}, { passive: false });
