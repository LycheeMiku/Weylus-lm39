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
    pressure_curve_preset: HTMLSelectElement;
    pressure_sensitivity: HTMLInputElement;
    gamma_out: HTMLOutputElement;
    min_pressure: HTMLInputElement;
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
    contactRateHz: number = 0;
    contactIntervalMs: number = 0;
    hudMode: string = "status";
    strokePreview: boolean = true;
    previewRateSetting: string = "24";
    previewRateHz: number = 24;
    ecoMode: boolean = false;
    minPressure: number = 0;
    gamma: number = 1.0;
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
        this.pressure_curve_preset = document.getElementById("pressure_curve_preset") as HTMLSelectElement;
        this.pressure_sensitivity = document.getElementById("pressure_sensitivity") as HTMLInputElement;
        this.gamma_out = document.getElementById("gamma_out") as HTMLOutputElement;
        this.min_pressure = document.getElementById("min_pressure") as HTMLInputElement;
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
                if (dbg) dbg.classList.toggle("hide", !debug_check.checked);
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
        this.hoverIntervalMs = this.hoverRateHz > 0 ? (1000.0 / this.hoverRateHz) * 0.85 : 0;
        this.contactRateHz = this.contact_rate_select ? (Number(this.contact_rate_select.value) || 0) : 0;
        this.contactIntervalMs = this.contactRateHz > 0 ? (1000.0 / this.contactRateHz) * 0.85 : 0;
        this.hudMode = this.hud_mode_select ? (this.hud_mode_select.value || "status") : "status";
        this.strokePreview = this.stroke_preview ? this.stroke_preview.checked : true;
        this.previewRateSetting = this.preview_rate_select ? (this.preview_rate_select.value || "24") : "24";
        this.previewRateHz = this.previewRateSetting === "auto"
            ? this.monitorRefreshHz
            : (Number(this.previewRateSetting) || 24);
        this.ecoMode = this.eco_mode ? this.eco_mode.checked : false;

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

        document.body.classList.toggle("eco-mode", this.ecoMode);
        document.body.dataset.bg = this.canvasBg;
        let isOledBg = this.canvasBg === "oled" || this.canvasBg === "oled_dots" || this.canvasBg === "oled_grid";
        document.body.classList.toggle("oled-bg", isOledBg);

        if (hudOverlay) {
            hudOverlay.syncVisibility();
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
            contact_rate: this.contact_rate_select ? this.contact_rate_select.value : "0",
            hud_mode: this.hud_mode_select ? this.hud_mode_select.value : "status",
            stroke_preview: this.stroke_preview.checked,
            preview_rate: this.preview_rate_select ? this.preview_rate_select.value : "24",
            eco_mode: this.eco_mode ? this.eco_mode.checked : false,
            sidebar_visible: this.visible,
            pressure_curve_preset: this.pressure_curve_preset.value,
            pressure_sensitivity: this.pressure_sensitivity.value,
            min_pressure: this.min_pressure.value,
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
            if (data.contact_rate !== undefined && this.contact_rate_select) {
                this.contact_rate_select.value = String(data.contact_rate);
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
            if (data.sidebar_visible !== undefined) {
                this.setSidebarVisible(!!data.sidebar_visible, false);
            }
            if (data.pressure_curve_preset !== undefined) this.pressure_curve_preset.value = data.pressure_curve_preset;
            if (data.pressure_sensitivity !== undefined) {
                this.pressure_sensitivity.value = data.pressure_sensitivity;
                this.gamma_out.value = data.pressure_sensitivity;
            }
            if (data.min_pressure !== undefined) this.min_pressure.value = data.min_pressure;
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
}

const STROKE_COLORS: string[] = [];
for (let i = 0; i <= 16; i++) {
    STROKE_COLORS.push(`rgba(59, 130, 246, ${i / 16})`);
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

    addPoint(pointerId: number, cssX: number, cssY: number, pressure: number, timeMs: number) {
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
        } else {
            pt = { x: cssX, y: cssY, pressure, time: timeMs };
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
            let key = (alphaIdx << 8) | widthIdx;

            if (key !== activeKey) {
                if (pathOpen) {
                    ctx.stroke();
                }
                ctx.strokeStyle = STROKE_COLORS[alphaIdx];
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

class PointerHandler {
    webSocket: WebSocket;
    canvas: HTMLCanvasElement;
    hud: HudOverlay;
    angleFilter: PenAngleFilter;
    debugOverlayEl: HTMLElement | null;
    lastDebugUpdateMs: number = 0;
    rateWindowStartMs: number = 0;
    rateEventCount: number = 0;
    currentRateHz: number = 0;
    txBuf: ArrayBuffer;
    txView: DataView;
    txViews: Uint8Array<ArrayBuffer>[] = [];
    singleEventArr: PointerEvent[] = [null as any];
    lastHoverSentMs: number = 0;
    pendingHoverEvent: PointerEvent | null = null;
    hoverFlushTimer: any = null;
    onHoverFlush: () => void;
    isDrawingUi: boolean = false;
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
        this.debugOverlayEl = document.getElementById("debug_overlay");
        this.txBuf = new ArrayBuffer(32 * BINARY_EVENT_BYTES);
        this.txView = new DataView(this.txBuf);
        this.rebuildTxViews(32);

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
        let isPureHoverMove =
            isMove &&
            (event.buttons & 0x3F) === 0 &&
            event.pressure === 0 &&
            this.lastSentButtons === 0;

        // Configurable hover rate limiting with trailing-edge flush (default 0 = Native Full refresh rate)
        if (isPureHoverMove) {
            let hoverInterval = settings.hoverIntervalMs;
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
            if (!isMove) {
                this.lastContactSentTs = 0;
            }
        }

        let rect = tabletEngine.getCanvasRect();
        let ar = tabletEngine.activeRect;
        let minP = settings.minPressure;
        let gamma = settings.gamma;
        let rotSens = settings.rotationSensitivity;
        let tiltSens = settings.tiltSensitivity;
        let angleSmooth = settings.angleSmoothing;
        let anglesEnabled = rotSens > 0.001 || tiltSens > 0.001;
        let contactInterval = settings.contactIntervalMs;
        let previewActive = settings.isStrokePreviewActive();
        let hudActive = settings.isHudActive();
        let debugActive = settings.debugOverlay && this.debugOverlayEl !== null;

        // Collect coalesced events for active contact moves; hover reuses pre-allocated 1-element array (zero GC)
        let rawEvents: PointerEvent[] | null = null;
        if (isMove && !isPureHoverMove && typeof (event as any).getCoalescedEvents === "function") {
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

        for (let i = 0; i < count; i++) {
            let ev = rawEvents[i];
            let cssX = ev.clientX - rect.left;
            let cssY = ev.clientY - rect.top;

            let normX = (cssX - ar.x) / ar.w;
            let normY = (cssY - ar.y) / ar.h;
            normX = Math.max(0, Math.min(1, normX));
            normY = Math.max(0, Math.min(1, normY));

            // Pressure curve & sensitivity mapping
            let pressure = ev.pressure;
            if (pressure > 0) {
                if (gamma > 0 && Math.abs(gamma - 1.0) > 0.01) {
                    pressure = Math.pow(pressure, 1.0 / gamma);
                }
                pressure = Math.max(minP, Math.min(1.0, pressure));
            }

            // Preserve outer buttons if Safari coalesced sub-event omits it while pressure > 0
            let evButtons = ev.buttons || (pressure > 0 ? event.buttons : 0);
            let evPointerType = ev.pointerType || event.pointerType || "pen";
            let isContact = (evButtons & 1) !== 0 || evTypeByte === PointerEventCode.DOWN || pressure > 0;

            if (i === count - 1) {
                this.setDrawingUi(isContact && !isLeave && evTypeByte !== PointerEventCode.UP);
            }

            if (hudActive && i === count - 1) {
                let state = "hover";
                if (evButtons & 32) state = "eraser";
                else if (evButtons & 2) state = "barrel";
                else if (isContact) state = "contact";
                else if (isLeave) state = "idle";
                this.hud.update(evPointerType, state, pressure, normX, normY, nowMs);
            }

            if (previewActive) {
                if (evTypeByte === PointerEventCode.DOWN || (isMove && isContact)) {
                    tabletEngine.addPoint(ev.pointerId, cssX, cssY, pressure, nowMs);
                } else if (evTypeByte === PointerEventCode.UP || isLeave) {
                    tabletEngine.endStroke(ev.pointerId);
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

            let evTs = ev.timeStamp || nowMs;
            if (isMove && isContact && contactInterval > 0 && this.lastContactSentTs > 0) {
                let dtContact = evTs - this.lastContactSentTs;
                if (dtContact >= 0 && dtContact < contactInterval) {
                    continue;
                }
            }

            if (debugActive && i === count - 1 && nowMs - this.lastDebugUpdateMs >= 100) {
                this.lastDebugUpdateMs = nowMs;
                let twistStr = outTwist === TWIST_DISABLED ? "OFF" : `${outTwist}°`;
                let modeStr = isContact ? "Draw" : "Hover";
                this.debugOverlayEl.textContent =
                    `${modeStr} ${this.currentRateHz} Hz | Twist: ${Math.round(rawTwist)}° → ${twistStr} (${Math.round(rotSens * 100)}%) | ` +
                    `Tilt: (${Math.round(rawTiltX)},${Math.round(rawTiltY)}) → (${tx},${ty}) (${Math.round(tiltSens * 100)}%)`;
            }

            let qx = Math.max(0, Math.min(65535, Math.round(normX * 65535)));
            let qy = Math.max(0, Math.min(65535, Math.round(normY * 65535)));
            let qp = Math.max(0, Math.min(65535, Math.round(pressure * 65535)));
            let buttonsByte = evButtons & 0xFF;

            // Deduplicate identical / sub-noise hover or static move events
            if (isMove && evTypeByte === this.lastSentType && buttonsByte === this.lastSentButtons) {
                if (buttonsByte === 0 && qp === 0) {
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
            }

            let btn = ev.button;
            if (btn === 2) btn = 1;
            else if (btn === 1) btn = 2;
            let buttonBit = btn < 0 ? 0 : 1 << btn;

            let offset = written * BINARY_EVENT_BYTES;
            view.setUint8(offset + 0, evTypeByte);
            view.setUint8(offset + 1, pointerTypeToByte(evPointerType));
            view.setUint16(offset + 2, ev.pointerId & 0xFFFF, true);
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

        if (written > 0 && this.webSocket.readyState === WebSocket.OPEN) {
            if (isPureHoverMove) {
                this.lastHoverSentMs = nowMs;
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

class ScreenWakeLock {
    sentinel: any = null;
    shouldHold: boolean = false;
    requestInFlight: boolean = false;
    loggedUnsupported: boolean = false;

    isSupported(): boolean {
        let nav: any = typeof navigator !== "undefined" ? navigator : null;
        return !!(nav && nav.wakeLock && typeof nav.wakeLock.request === "function");
    }

    needsAcquire(): boolean {
        return this.shouldHold &&
            this.sentinel === null &&
            !this.requestInFlight &&
            document.visibilityState === "visible" &&
            this.isSupported();
    }

    setActive(active: boolean) {
        this.shouldHold = active;
        if (active) {
            this.acquire();
        } else {
            this.release();
        }
    }

    acquire() {
        if (!this.shouldHold || this.sentinel !== null || this.requestInFlight) {
            return;
        }
        if (document.visibilityState !== "visible") {
            return;
        }
        if (!this.isSupported()) {
            if (!this.loggedUnsupported) {
                this.loggedUnsupported = true;
                log(LogLevel.DEBUG, "Screen Wake Lock API unavailable (requires HTTPS secure context)");
            }
            return;
        }
        this.requestInFlight = true;
        (navigator as any).wakeLock.request("screen").then(
            (sentinel: any) => {
                this.requestInFlight = false;
                if (!this.shouldHold || document.visibilityState !== "visible") {
                    if (sentinel && typeof sentinel.release === "function") {
                        sentinel.release().catch(() => {});
                    }
                    return;
                }
                this.sentinel = sentinel;
                if (sentinel && typeof sentinel.addEventListener === "function") {
                    sentinel.addEventListener("release", () => {
                        if (this.sentinel === sentinel) {
                            this.sentinel = null;
                        }
                    });
                }
                log(LogLevel.DEBUG, "Screen Wake Lock acquired");
            },
            (err: any) => {
                this.requestInFlight = false;
                log(LogLevel.DEBUG, `Screen Wake Lock request skipped: ${err?.name || err}`);
            }
        );
    }

    release() {
        let s = this.sentinel;
        this.sentinel = null;
        if (s && typeof s.release === "function") {
            s.release().catch(() => {});
        }
    }
}

let settings: Settings;
let hudOverlay: HudOverlay;
let tabletEngine: TabletEngine;
let pointerHandler: PointerHandler;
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

        hudOverlay.setDisconnected(false);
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
            pointerHandler.setDrawingUi(false);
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
        if (reconnectTimer) {
            clearTimeout(reconnectTimer);
            reconnectTimer = null;
        }
        screenWakeLock.release();
    } else if (document.visibilityState === "visible") {
        retryConnect(false);
        if (screenWakeLock.shouldHold) {
            screenWakeLock.acquire();
        }
    }
});

window.addEventListener("pagehide", () => {
    screenWakeLock.release();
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
    if (screenWakeLock.needsAcquire()) {
        screenWakeLock.acquire();
    }
}, { passive: true });
