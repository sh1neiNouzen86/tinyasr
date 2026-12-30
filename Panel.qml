import QtQuick
import QtQuick.Layouts
import Quickshell
import Quickshell.Io
import Quickshell.Wayland
import qs.Commons
import qs.Commons as Commons
import qs.Ui
import "components" as AsrUi

Panel {
  id: root
  moduleName: "io.github.sh1neinouzen86.tinyasr"
  ipcTarget: ""
  manageIpc: false

  implicitWidth: barButton.implicitWidth
  implicitHeight: barButton.implicitHeight

  readonly property color mutedColor: Util.alpha(Commons.Color.popups.text, 0.62)
  readonly property color subtleBg: Util.alpha(Commons.Color.popups.text, 0.06)
  readonly property color pillBg: Util.alpha(Commons.Color.popups.text, 0.09)
  readonly property color dividerColor: Util.alpha(Commons.Color.popups.text, 0.10)

  property bool showHudSetting: setting("showHud", true) !== false
  property bool showLivePreview: setting("showLivePreview", true) !== false
  property bool showTimer: setting("showTimer", true) !== false
  property string configuredCtlPath: String(setting("ctlPath", "") || "")

  property bool popupOpen: false
  property bool modelsExpanded: false
  property bool ctlMissing: false
  property bool hasSnapshot: false
  property string copiedEntryId: ""

  // Live state (directly overridable via `omarchy agent look plugin --set`)
  property string phase: "idle"
  property string lastError: ""
  property string daemonVersion: "0.1.0"
  property string modelId: "en-es-it-pt"
  property string language: "en"
  property string detectedLanguage: ""
  property string modeId: "default"
  property string outputMode: "type-and-copy"
  property real inputGainDb: 12.0
  property bool autoGain: true
  property bool debugMode: false
  property int autoStopSilenceSecs: 0
  property bool daemonShowHud: true
  property bool notifyOnComplete: false
  property string shortcutLabel: "Alt+Space · Right Alt"
  property int vocabCount: 0
  property int replacementCount: 0

  property bool activeModelInstalled: false
  property bool activeModelLoaded: false
  property bool vadInstalled: false
  property bool lidInstalled: false
  property var loadedLanguages: ["en", "es", "it", "pt"]

  property real elapsedSecs: 0.0
  property real audioLevel: 0.0
  property string liveText: ""
  property real debugRawDb: -96.0
  property real debugOutDb: -96.0
  property real debugPeakDb: -96.0
  property real debugFloorDb: -96.0
  property real debugAgcDb: 0.0
  property real debugPushMs: 0.0
  property bool debugLimiterActive: false
  property var spectrogramHistory: []
  property int spectrogramVersion: 0
  property real downloadProgress: 0.0
  property string downloadStep: ""
  property string downloadModelId: ""
  property string lastTranscript: ""

  property var modes: [
    { id: "default", name: "Dictation" },
    { id: "clean", name: "Clean Prose" },
    { id: "code", name: "Technical" },
    { id: "notes", name: "Notes" },
    { id: "clipboard", name: "Clipboard" },
    { id: "fast", name: "Fast Draft" }
  ]
  property var historyItems: []
  property var modelCatalog: [
    { id: "en-es-it-pt", label: "English / Spanish / Italian / Portuguese", sizeMib: 30.7, languages: ["en", "es", "it", "pt"], installed: false, active: true },
    { id: "en-ru-uk", label: "English / Russian / Ukrainian", sizeMib: 31.9, languages: ["en", "ru", "uk"], installed: false, active: false },
    { id: "vi", label: "Vietnamese", sizeMib: 35.1, languages: ["vi"], installed: false, active: false },
    { id: "ja", label: "Japanese", sizeMib: 37.0, languages: ["ja"], installed: false, active: false },
    { id: "zh", label: "Chinese (Mandarin)", sizeMib: 35.5, languages: ["zh"], installed: false, active: false },
    { id: "ko", label: "Korean", sizeMib: 36.0, languages: ["ko"], installed: false, active: false },
    { id: "fr-de", label: "French / German", sizeMib: 30.8, languages: ["fr", "de"], installed: false, active: false }
  ]

  readonly property bool isRecording: root.phase === "recording"
  readonly property bool isTranscribing: root.phase === "transcribing"
  readonly property bool isDownloading: root.phase === "downloading"
  readonly property bool isLive: root.isRecording || root.isTranscribing
  readonly property bool hudVisible: root.showHudSetting && root.daemonShowHud && root.isLive

  readonly property var silencePresets: [0, 2, 4, 6]
  readonly property var gainPresets: [0, 6, 12, 18, 24]
  readonly property var outputPresets: [
    { id: "type-and-copy", labelKey: "label.output.typeAndCopy" },
    { id: "type-only", labelKey: "label.output.typeOnly" },
    { id: "copy-only", labelKey: "label.output.copyOnly" },
    { id: "paste-shortcut", labelKey: "label.output.pasteShortcut" }
  ]

  function close() {
    popupOpen = false
  }

  function sanitizePlain(raw) {
    return String(raw || "")
      .replace(/</g, "\u2039")
      .replace(/>/g, "\u203A")
      .replace(/[\r\n]+/g, " ")
      .slice(0, 180)
  }

  function formatDuration(secs) {
    var total = Math.max(0, Math.floor(Number(secs) || 0))
    var m = Math.floor(total / 60)
    var s = total % 60
    return m + ":" + (s < 10 ? "0" + s : String(s))
  }

  function installedModelCount() {
    var count = 0
    for (var i = 0; i < root.modelCatalog.length; i++) {
      if (root.modelCatalog[i] && root.modelCatalog[i].installed) count++
    }
    return count
  }

  function currentModeName() {
    for (var i = 0; i < root.modes.length; i++) {
      if (root.modes[i] && root.modes[i].id === root.modeId) return String(root.modes[i].name)
    }
    return "Dictation"
  }

  function barText() {
    if (root.isRecording) {
      return root.showTimer
        ? ("\u{F147D} " + root.formatDuration(root.elapsedSecs))
        : "\u{F147D}"
    }
    if (root.isTranscribing) return "\u{F0430}"
    if (root.isDownloading) {
      var pct = Math.max(0, Math.min(100, Math.round(root.downloadProgress * 100)))
      return "\u{F01DA} " + pct + "%"
    }
    if (root.ctlMissing || (root.hasSnapshot && !root.activeModelInstalled)) {
      return "\u{F036E}"
    }
    return "\u{F036C}"
  }

  function barTooltip() {
    if (root.ctlMissing) return strings.t("status.missing")
    if (root.isRecording) return strings.t("tooltip.recording").arg(root.formatDuration(root.elapsedSecs))
    if (root.isTranscribing) return strings.t("tooltip.transcribing")
    if (root.isDownloading) {
      var pct = Math.max(0, Math.min(100, Math.round(root.downloadProgress * 100)))
      return strings.t("tooltip.downloading").arg(Commons.I18n.formatNumber(pct))
    }
    if (root.phase === "error" && root.lastError.length > 0) {
      return strings.t("tooltip.error").arg(root.sanitizePlain(root.lastError))
    }
    if (root.hasSnapshot && !root.activeModelInstalled) return strings.t("tooltip.noModel")
    return strings.t("tooltip.idle")
  }

  function statusBadgeText() {
    if (root.isRecording) return strings.t("status.recording")
    if (root.isTranscribing) return strings.t("status.transcribing")
    if (root.isDownloading) return strings.t("status.downloading")
    if (root.phase === "error") return strings.t("status.error")
    if (root.hasSnapshot && !root.activeModelInstalled) return strings.t("status.noModel")
    return strings.t("status.ready")
  }

  function ctlRunnerScript() {
    if (root.configuredCtlPath.length > 0) {
      return 'exec "$1" "$@"'
    }
    return 'plugin_dir="$1"; shift; for p in "$(command -v tinyasr-ctl 2>/dev/null)" "$HOME/.local/bin/tinyasr-ctl" "$plugin_dir/target/release/tinyasr-ctl"; do ' +
           'if [ -n "$p" ] && [ -x "$p" ]; then exec "$p" "$@"; fi; done; exit 127'
  }

  function buildCtlCommand(args) {
    var pluginDir = decodeURIComponent(Qt.resolvedUrl(".").toString().replace(/^file:\/\//, ""))
    var firstArg = root.configuredCtlPath.length > 0 ? root.configuredCtlPath : pluginDir
    var cmd = ["sh", "-c", root.ctlRunnerScript(), "_", firstArg]
    for (var i = 0; i < args.length; i++) {
      cmd.push(String(args[i]))
    }
    return cmd
  }

  function runCtl(args) {
    Quickshell.execDetached(root.buildCtlCommand(args))
  }

  function markCopied(entryId) {
    root.copiedEntryId = entryId
    copiedResetTimer.restart()
  }

  function ingestLine(line) {
    var trimmed = String(line || "").trim()
    if (trimmed.length === 0 || trimmed.length > 262144 || trimmed.charAt(0) !== "{") return
    try {
      var data = JSON.parse(trimmed)
      root.hasSnapshot = true
      root.ctlMissing = false
      if (data.version) root.daemonVersion = String(data.version).slice(0, 24)
      if (data.phase) root.phase = String(data.phase)
      root.lastError = data.lastError ? String(data.lastError).slice(0, 300) : ""
      root.lastTranscript = data.lastTranscript ? String(data.lastTranscript).slice(0, 4000) : ""

      if (data.settings) {
        root.modelId = String(data.settings.modelId || "en-es-it-pt")
        root.language = String(data.settings.language || "en")
        root.modeId = String(data.settings.modeId || "default")
        root.outputMode = String(data.settings.outputMode || "type-and-copy")
        root.inputGainDb = (data.settings.inputGainDb === undefined || data.settings.inputGainDb === null)
          ? 12.0 : Number(data.settings.inputGainDb)
        root.autoGain = data.settings.autoGain !== false
        root.debugMode = Boolean(data.settings.debugMode)
        root.autoStopSilenceSecs = Number(data.settings.autoStopSilenceSecs) || 0
        root.daemonShowHud = data.settings.showHud !== false
        root.notifyOnComplete = Boolean(data.settings.notifyOnComplete)
        var rawShortcut = String(data.settings.shortcut || "").trim()
        root.shortcutLabel = rawShortcut.length > 0 ? rawShortcut.slice(0, 48) : "Alt+Space · Right Alt"
        root.vocabCount = Array.isArray(data.settings.vocabulary) ? data.settings.vocabulary.length : 0
        root.replacementCount = Array.isArray(data.settings.replacements) ? data.settings.replacements.length : 0
      }

      if (data.assets) {
        root.activeModelInstalled = Boolean(data.assets.activeModelInstalled)
        root.activeModelLoaded = Boolean(data.assets.activeModelLoaded)
        root.vadInstalled = Boolean(data.assets.vadInstalled)
        root.lidInstalled = Boolean(data.assets.lidInstalled)
        if (Array.isArray(data.assets.loadedLanguages) && data.assets.loadedLanguages.length > 0) {
          root.loadedLanguages = data.assets.loadedLanguages.slice(0, 8)
        }
      }

      if (data.live) {
        root.elapsedSecs = Number(data.live.elapsedSecs) || 0
        root.audioLevel = Math.max(0, Math.min(1, Number(data.live.audioLevel) || 0))
        root.detectedLanguage = data.live.detectedLanguage ? String(data.live.detectedLanguage) : ""
        root.liveText = data.live.combinedText ? String(data.live.combinedText).slice(0, 1200) : ""
        if (data.live.debug && Array.isArray(data.live.debug.spectrum)) {
          root.debugRawDb = Number(data.live.debug.rawRmsDb) || -96
          root.debugOutDb = Number(data.live.debug.boostedRmsDb) || -96
          root.debugPeakDb = Number(data.live.debug.peakDb) || -96
          root.debugFloorDb = Number(data.live.debug.noiseFloorDb) || -96
          root.debugAgcDb = Number(data.live.debug.agcGainDb) || 0
          root.debugPushMs = Number(data.live.debug.pushMs) || 0
          root.debugLimiterActive = Boolean(data.live.debug.limiterActive)
          var bins = data.live.debug.spectrum.slice(0, 24)
          var hist = root.spectrogramHistory
          hist.push(bins)
          if (hist.length > 64) hist.shift()
          root.spectrogramHistory = hist
          root.spectrogramVersion++
          if (spectrogramCanvas.visible) spectrogramCanvas.requestPaint()
        } else if (!data.live.active) {
          root.spectrogramHistory = []
        }
      }

      if (data.download) {
        root.downloadModelId = String(data.download.modelId || "")
        root.downloadProgress = Math.max(0, Math.min(1, Number(data.download.progress) || 0))
        root.downloadStep = String(data.download.step || "")
      } else {
        root.downloadModelId = ""
        root.downloadProgress = 0
        root.downloadStep = ""
      }

      if (Array.isArray(data.modes) && data.modes.length > 0) {
        root.modes = data.modes.slice(0, 10)
      }
      if (Array.isArray(data.history)) {
        root.historyItems = data.history.slice(0, 8)
      }
      if (Array.isArray(data.models) && data.models.length > 0) {
        root.modelCatalog = data.models.slice(0, 40)
      }
    } catch (e) {
      // Ignore partial or malformed JSON lines
    }
  }

  Translations {
    id: strings
    directory: Qt.resolvedUrl("i18n")
  }

  // Cancel any live microphone capture immediately if the session locks.
  Connections {
    target: root.bar && root.bar.shell ? root.bar.shell : null
    ignoreUnknownSignals: true
    function onSessionLockedChanged() {
      if (root.bar && root.bar.shell && root.bar.shell.sessionLocked && root.isRecording) {
        root.runCtl(["cancel"])
      }
    }
  }

  Process {
    id: streamProc
    command: root.buildCtlCommand(["stream"])
    running: true
    stdout: SplitParser {
      onRead: function(line) { root.ingestLine(line) }
    }
    onExited: function(code) {
      if (code === 127) {
        root.ctlMissing = true
      } else {
        reconnectTimer.start()
      }
    }
  }

  Timer {
    id: reconnectTimer
    interval: 4000
    repeat: false
    onTriggered: {
      if (!streamProc.running && !root.ctlMissing) {
        streamProc.command = root.buildCtlCommand(["stream"])
        streamProc.running = true
      }
    }
  }

  Timer {
    id: copiedResetTimer
    interval: 1500
    repeat: false
    onTriggered: root.copiedEntryId = ""
  }

  component InlineSwitch: Rectangle {
    id: sw
    property bool checked: false
    signal toggled()

    implicitWidth: Style.space(34)
    implicitHeight: Style.space(18)
    radius: Style.space(9)
    color: sw.checked ? Commons.Color.accent : Util.alpha(Commons.Color.popups.text, 0.22)
    Behavior on color { ColorAnimation { duration: Style.duration(150) } }

    Rectangle {
      width: Style.space(12)
      height: Style.space(12)
      radius: Style.space(6)
      y: Style.space(3)
      x: sw.checked ? (sw.width - width - Style.space(3)) : Style.space(3)
      color: Commons.Color.popups.background
      Behavior on x { NumberAnimation { duration: Style.duration(150); easing.type: Easing.OutCubic } }
    }

    MouseArea {
      anchors.fill: parent
      cursorShape: Qt.PointingHandCursor
      onClicked: sw.toggled()
    }
  }

  WidgetButton {
    id: barButton
    bar: root.bar
    active: root.isRecording || root.isTranscribing
    text: root.barText()
    tooltipText: root.barTooltip()
    onPressed: function(mouseButton) {
      if (mouseButton === Qt.RightButton) {
        root.runCtl(["toggle"])
      } else if (mouseButton === Qt.MiddleButton) {
        root.runCtl(["copy-last"])
      } else {
        root.popupOpen = !root.popupOpen
      }
    }
  }

  // ── Superwhisper-style Floating Live Recording HUD ────────────────────────
  OverlayWindow {
    id: hudWindow
    shown: root.hudVisible
    shownKeyboardFocus: WlrKeyboardFocus.None
    WlrLayershell.namespace: "omarchy-tinyasr-hud"
    mask: Region {
      item: hudPill
    }

    Rectangle {
      id: hudPill
      anchors.horizontalCenter: parent.horizontalCenter
      anchors.bottom: parent.bottom
      anchors.bottomMargin: Style.space(32)
      width: Math.min(
        parent.width - Style.space(40),
        Math.max(root.debugMode ? Style.space(440) : Style.space(300), hudCol.implicitWidth + Style.space(28))
      )
      height: hudCol.implicitHeight + Style.space(20)
      radius: Style.space(14)
      color: Util.alpha(Commons.Color.popups.background, 0.94)
      border.width: 1
      border.color: root.isRecording ? Commons.Color.accent : Util.alpha(Commons.Color.popups.text, 0.18)

      opacity: root.hudVisible ? 1.0 : 0.0
      scale: root.hudVisible ? 1.0 : 0.96
      Behavior on opacity { NumberAnimation { duration: root.hudVisible ? Style.duration(180) : Style.duration(120); easing.type: Easing.OutCubic } }
      Behavior on scale {
        NumberAnimation {
          duration: root.hudVisible ? Style.duration(180) : Style.duration(120)
          easing.type: Easing.Bezier
          easing.bezierCurve: Style.easeOut
        }
      }

      ColumnLayout {
        id: hudCol
        anchors.centerIn: parent
        width: Math.min(Style.space(520), parent.width - Style.space(28))
        spacing: Style.space(6)

        RowLayout {
          Layout.fillWidth: true
          spacing: Style.space(10)

          // Live reactive 7-bar voice meter
          Row {
            spacing: Style.space(2)
            Layout.alignment: Qt.AlignVCenter
            Repeater {
              model: [0.42, 0.72, 0.95, 1.0, 0.9, 0.68, 0.45]
              Rectangle {
                required property real modelData
                anchors.verticalCenter: parent.verticalCenter
                width: Style.space(3)
                height: root.isRecording
                  ? Math.max(Style.space(4), Math.round(Style.space(4) + root.audioLevel * modelData * Style.space(16)))
                  : Style.space(6)
                radius: Style.space(2)
                color: root.isRecording ? Commons.Color.accent : root.mutedColor
                Behavior on height { NumberAnimation { duration: Style.duration(80); easing.type: Easing.OutCubic } }
              }
            }
          }

          AsrUi.PlainText {
            text: root.isRecording
              ? (root.currentModeName() + " · " + (root.detectedLanguage.length > 0 ? root.detectedLanguage.toUpperCase() : root.language.toUpperCase()))
              : strings.t("hud.transcribing")
            font.bold: true
            font.pixelSize: Style.font.caption
            color: Commons.Color.popups.text
            Layout.fillWidth: true
          }

          AsrUi.PlainText {
            visible: root.isRecording
            text: root.formatDuration(root.elapsedSecs)
            font.pixelSize: Style.font.caption
            color: Commons.Color.accent
          }

          // Inline Stop & Insert button
          Rectangle {
            visible: root.isRecording
            width: stopIcon.implicitWidth + Style.space(12)
            height: Style.space(22)
            radius: Style.space(6)
            color: Commons.Color.accent
            AsrUi.PlainText {
              id: stopIcon
              anchors.centerIn: parent
              text: "\u{F04DB}"
              font.pixelSize: Style.font.caption
              color: Commons.Color.popups.background
            }
            MouseArea {
              anchors.fill: parent
              cursorShape: Qt.PointingHandCursor
              onClicked: root.runCtl(["stop"])
            }
          }

          // Inline Cancel button
          Rectangle {
            visible: root.isRecording
            width: cancelIcon.implicitWidth + Style.space(10)
            height: Style.space(22)
            radius: Style.space(6)
            color: root.pillBg
            AsrUi.PlainText {
              id: cancelIcon
              anchors.centerIn: parent
              text: "\u{F0156}"
              font.pixelSize: Style.font.caption
              color: root.mutedColor
            }
            MouseArea {
              anchors.fill: parent
              cursorShape: Qt.PointingHandCursor
              onClicked: root.runCtl(["cancel"])
            }
          }
        }

        // Live streaming transcript line inside HUD
        AsrUi.PlainText {
          visible: root.showLivePreview && (root.liveText.length > 0 || root.isRecording)
          Layout.fillWidth: true
          text: root.liveText.length > 0 ? root.liveText : strings.t("hud.listening")
          color: root.liveText.length > 0 ? Commons.Color.popups.text : root.mutedColor
          font.pixelSize: Style.font.body
          wrapMode: Text.Wrap
          maximumLineCount: 2
          elide: Text.ElideLeft
        }

        // Live Debug Spectrogram Waterfall + DSP Telemetry (shown when debugMode is enabled)
        ColumnLayout {
          visible: root.debugMode && root.isRecording
          Layout.fillWidth: true
          spacing: Style.space(4)

          Rectangle {
            Layout.fillWidth: true
            height: Style.space(84)
            radius: Style.space(6)
            color: Util.alpha("#000000", 0.55)
            border.width: 1
            border.color: Util.alpha(Commons.Color.popups.text, 0.12)
            clip: true

            Canvas {
              id: spectrogramCanvas
              anchors.fill: parent
              anchors.margins: 1
              visible: root.debugMode && root.isRecording

              function heatColor(v) {
                var t = Math.max(0, Math.min(1, v))
                if (t < 0.08) return "rgba(10, 12, 20, 0.85)"
                var r, g, b
                if (t < 0.35) {
                  var u = (t - 0.08) / 0.27
                  r = Math.round(18 + u * 54)
                  g = Math.round(24 + u * 26)
                  b = Math.round(68 + u * 112)
                } else if (t < 0.68) {
                  var u2 = (t - 0.35) / 0.33
                  r = Math.round(72 + u2 * 168)
                  g = Math.round(50 + u2 * 48)
                  b = Math.round(180 - u2 * 70)
                } else {
                  var u3 = (t - 0.68) / 0.32
                  r = Math.round(240 + u3 * 15)
                  g = Math.round(98 + u3 * 150)
                  b = Math.round(110 + u3 * 90)
                }
                return "rgb(" + r + "," + g + "," + b + ")"
              }

              onPaint: {
                var ctx = getContext("2d")
                var w = width
                var h = height
                ctx.clearRect(0, 0, w, h)
                ctx.fillStyle = "rgba(8, 10, 16, 0.92)"
                ctx.fillRect(0, 0, w, h)

                var hist = root.spectrogramHistory
                var cols = 64
                var rows = 24
                var cellW = w / cols
                var cellH = h / rows

                // Draw scrolling waterfall left-to-right (newest at right edge)
                var startCol = cols - hist.length
                for (var c = 0; c < hist.length; c++) {
                  var frame = hist[c]
                  if (!frame) continue
                  var x = (startCol + c) * cellW
                  for (var r = 0; r < rows && r < frame.length; r++) {
                    var val = Number(frame[r]) || 0
                    if (val <= 0.06) continue
                    var y = h - (r + 1) * cellH
                    ctx.fillStyle = heatColor(val)
                    ctx.fillRect(x, y, Math.ceil(cellW), Math.ceil(cellH))
                  }
                }

                // Subtle speech-band reference lines (300 Hz, 1 kHz, 3 kHz)
                ctx.fillStyle = "rgba(255, 255, 255, 0.14)"
                ctx.fillRect(0, Math.round(h * 0.68), w, 1)
                ctx.fillRect(0, Math.round(h * 0.43), w, 1)
                ctx.fillRect(0, Math.round(h * 0.20), w, 1)
              }
            }

            // Compact frequency axis overlay (60 Hz .. 8 kHz)
            Column {
              anchors.left: parent.left
              anchors.top: parent.top
              anchors.bottom: parent.bottom
              anchors.margins: Style.space(4)
              spacing: Style.space(13)
              AsrUi.PlainText { text: "8k"; font.pixelSize: Math.max(8, Style.font.caption - 2); color: Util.alpha("#ffffff", 0.58) }
              AsrUi.PlainText { text: "3k"; font.pixelSize: Math.max(8, Style.font.caption - 2); color: Util.alpha("#ffffff", 0.58) }
              AsrUi.PlainText { text: "1k"; font.pixelSize: Math.max(8, Style.font.caption - 2); color: Util.alpha("#ffffff", 0.58) }
              AsrUi.PlainText { text: "60"; font.pixelSize: Math.max(8, Style.font.caption - 2); color: Util.alpha("#ffffff", 0.58) }
            }
          }

          // Live DSP telemetry readout
          RowLayout {
            Layout.fillWidth: true
            spacing: Style.space(8)

            AsrUi.PlainText {
              text: "RAW " + root.debugRawDb.toFixed(0) + "dB \u2192 OUT " + root.debugOutDb.toFixed(0) + "dB"
                + " · PK " + root.debugPeakDb.toFixed(0) + "dB"
                + " · AGC " + (root.debugAgcDb >= 0 ? "+" : "") + root.debugAgcDb.toFixed(1) + "dB"
                + " · FLR " + root.debugFloorDb.toFixed(0) + "dB"
              font.pixelSize: Math.max(9, Style.font.caption - 1)
              color: root.mutedColor
              Layout.fillWidth: true
            }

            AsrUi.PlainText {
              visible: root.debugLimiterActive
              text: "LIM"
              font.pixelSize: Math.max(9, Style.font.caption - 1)
              font.bold: true
              color: Commons.Color.urgent
            }

            AsrUi.PlainText {
              text: root.debugPushMs.toFixed(1) + "ms"
              font.pixelSize: Math.max(9, Style.font.caption - 1)
              color: Commons.Color.accent
            }
          }
        }
      }
    }
  }

  // ── Bar Popover Card ──────────────────────────────────────────────────────
  PopupCard {
    id: popup
    anchorItem: root
    bar: root.bar
    owner: root
    open: root.popupOpen
    contentWidth: popup.fittedContentWidth(Style.space(372))
    contentHeight: popup.fittedContentHeight(contentCol.implicitHeight, Style.space(680))

    ColumnLayout {
      id: contentCol
      width: parent.width
      spacing: Style.space(9)

      // Header
      RowLayout {
        Layout.fillWidth: true
        spacing: Style.space(8)

        AsrUi.PlainText {
          text: "\u{F036C} " + strings.t("title")
          font.pixelSize: Style.font.subtitle
          font.bold: true
          color: root.isLive ? Commons.Color.accent : Commons.Color.popups.text
          Layout.fillWidth: true
        }

        Rectangle {
          width: statusLbl.implicitWidth + Style.space(12)
          height: statusLbl.implicitHeight + Style.space(4)
          radius: Style.space(4)
          color: root.isRecording
            ? Util.alpha(Commons.Color.accent, 0.22)
            : (root.phase === "error" ? Util.alpha(Commons.Color.urgent, 0.22) : root.pillBg)

          AsrUi.PlainText {
            id: statusLbl
            anchors.centerIn: parent
            text: root.statusBadgeText()
            font.pixelSize: Style.font.caption
            font.bold: true
            color: root.isRecording
              ? Commons.Color.accent
              : (root.phase === "error" ? Commons.Color.urgent : root.mutedColor)
          }
        }
      }

      // Missing binary notice
      Rectangle {
        visible: root.ctlMissing
        Layout.fillWidth: true
        implicitHeight: missingText.implicitHeight + Style.space(12)
        radius: Style.space(6)
        color: Util.alpha(Commons.Color.urgent, 0.14)

        AsrUi.PlainText {
          id: missingText
          anchors.fill: parent
          anchors.margins: Style.space(6)
          text: strings.t("missing.hint")
          wrapMode: Text.Wrap
          font.pixelSize: Style.font.caption
          color: Commons.Color.popups.text
        }
      }

      // Error banner
      Rectangle {
        visible: !root.ctlMissing && root.lastError.length > 0
        Layout.fillWidth: true
        implicitHeight: errRow.implicitHeight + Style.space(10)
        radius: Style.space(6)
        color: Util.alpha(Commons.Color.urgent, 0.14)

        RowLayout {
          id: errRow
          anchors.fill: parent
          anchors.margins: Style.space(6)
          spacing: Style.space(6)
          AsrUi.PlainText {
            text: root.lastError
            wrapMode: Text.Wrap
            font.pixelSize: Style.font.caption
            color: Commons.Color.popups.text
            Layout.fillWidth: true
          }
          AsrUi.PlainText {
            text: "\u{F0156}"
            font.pixelSize: Style.font.caption
            color: root.mutedColor
            MouseArea {
              anchors.fill: parent
              cursorShape: Qt.PointingHandCursor
              onClicked: root.runCtl(["cancel"])
            }
          }
        }
      }

      // Download progress banner
      Rectangle {
        visible: root.isDownloading
        Layout.fillWidth: true
        implicitHeight: dlCol.implicitHeight + Style.space(12)
        radius: Style.space(6)
        color: root.subtleBg

        ColumnLayout {
          id: dlCol
          anchors.fill: parent
          anchors.margins: Style.space(8)
          spacing: Style.space(5)

          RowLayout {
            Layout.fillWidth: true
            AsrUi.PlainText {
              text: root.downloadStep.length > 0 ? root.downloadStep : strings.t("status.downloading")
              font.pixelSize: Style.font.caption
              Layout.fillWidth: true
            }
            AsrUi.PlainText {
              text: Commons.I18n.formatNumber(Math.round(root.downloadProgress * 100)) + "%"
              font.pixelSize: Style.font.caption
              font.bold: true
              color: Commons.Color.accent
            }
          }

          Rectangle {
            Layout.fillWidth: true
            height: Style.space(4)
            radius: Style.space(2)
            color: root.pillBg
            Rectangle {
              width: parent.width * root.downloadProgress
              height: parent.height
              radius: parent.radius
              color: Commons.Color.accent
              Behavior on width { NumberAnimation { duration: Style.duration(180); easing.type: Easing.OutCubic } }
            }
          }
        }
      }

      // Primary Action Row (Record / Stop / Cancel or One-Click Install Default Model)
      RowLayout {
        visible: !root.ctlMissing
        Layout.fillWidth: true
        spacing: Style.space(6)

        Rectangle {
          visible: !root.activeModelInstalled && !root.isDownloading && root.hasSnapshot
          Layout.fillWidth: true
          height: Style.space(34)
          radius: Style.space(7)
          color: Commons.Color.accent

          AsrUi.PlainText {
            anchors.centerIn: parent
            text: "\u{F01DA}  " + strings.t("action.installDefault")
            font.bold: true
            font.pixelSize: Style.font.caption
            color: Commons.Color.popups.background
          }

          MouseArea {
            anchors.fill: parent
            cursorShape: Qt.PointingHandCursor
            onClicked: root.runCtl(["models", "download", "en-es-it-pt", "--async"])
          }
        }

        Rectangle {
          visible: root.activeModelInstalled || !root.hasSnapshot
          Layout.fillWidth: true
          height: Style.space(34)
          radius: Style.space(7)
          color: root.isRecording ? Commons.Color.urgent : Commons.Color.accent
          opacity: root.isDownloading || root.isTranscribing ? 0.55 : 1.0

          AsrUi.PlainText {
            anchors.centerIn: parent
            text: root.isRecording
              ? ("\u{F04DB}  " + strings.t("action.stop") + "  " + root.formatDuration(root.elapsedSecs))
              : ("\u{F036C}  " + strings.t("action.record"))
            font.bold: true
            font.pixelSize: Style.font.body
            color: Commons.Color.popups.background
          }

          MouseArea {
            anchors.fill: parent
            enabled: !root.isDownloading && !root.isTranscribing
            cursorShape: Qt.PointingHandCursor
            onClicked: root.runCtl(["toggle"])
          }
        }

        Rectangle {
          visible: root.isRecording
          width: cancelBtnLbl.implicitWidth + Style.space(18)
          height: Style.space(34)
          radius: Style.space(7)
          color: root.pillBg

          AsrUi.PlainText {
            id: cancelBtnLbl
            anchors.centerIn: parent
            text: strings.t("action.cancel")
            font.pixelSize: Style.font.caption
            color: Commons.Color.popups.text
          }

          MouseArea {
            anchors.fill: parent
            cursorShape: Qt.PointingHandCursor
            onClicked: root.runCtl(["cancel"])
          }
        }

        Rectangle {
          visible: !root.isRecording && root.lastTranscript.length > 0
          width: copyLastLbl.implicitWidth + Style.space(16)
          height: Style.space(34)
          radius: Style.space(7)
          color: root.pillBg

          AsrUi.PlainText {
            id: copyLastLbl
            anchors.centerIn: parent
            text: root.copiedEntryId === "__last__" ? strings.t("label.copied") : ("\u{F018F} " + strings.t("action.copyLast"))
            font.pixelSize: Style.font.caption
            color: root.copiedEntryId === "__last__" ? Commons.Color.accent : Commons.Color.popups.text
          }

          MouseArea {
            anchors.fill: parent
            cursorShape: Qt.PointingHandCursor
            onClicked: {
              root.runCtl(["copy-last"])
              root.markCopied("__last__")
            }
          }
        }
      }

      // Live transcript preview box inside popover when recording
      Rectangle {
        visible: root.isRecording && root.liveText.length > 0
        Layout.fillWidth: true
        implicitHeight: popLiveText.implicitHeight + Style.space(12)
        radius: Style.space(6)
        color: root.subtleBg

        AsrUi.PlainText {
          id: popLiveText
          anchors.fill: parent
          anchors.margins: Style.space(6)
          text: root.liveText
          wrapMode: Text.Wrap
          maximumLineCount: 3
          font.pixelSize: Style.font.caption
        }
      }

      Rectangle { Layout.fillWidth: true; height: 1; color: root.dividerColor }

      // Superwhisper Modes
      ColumnLayout {
        Layout.fillWidth: true
        spacing: Style.space(5)

        AsrUi.PlainText {
          text: strings.t("section.mode")
          font.pixelSize: Style.font.caption
          font.bold: true
          color: root.mutedColor
        }

        Flow {
          Layout.fillWidth: true
          spacing: Style.space(5)

          Repeater {
            model: root.modes
            Rectangle {
              id: modeChip
              required property var modelData
              readonly property bool selected: modelData && modelData.id === root.modeId
              width: modeChipLbl.implicitWidth + Style.space(14)
              height: Style.space(24)
              radius: Style.space(5)
              color: modeChip.selected ? Util.alpha(Commons.Color.accent, 0.22) : root.pillBg
              border.width: modeChip.selected ? 1 : 0
              border.color: Commons.Color.accent

              AsrUi.PlainText {
                id: modeChipLbl
                anchors.centerIn: parent
                text: modeChip.modelData ? String(modeChip.modelData.name) : ""
                font.pixelSize: Style.font.caption
                font.bold: modeChip.selected
                color: modeChip.selected ? Commons.Color.accent : Commons.Color.popups.text
              }

              MouseArea {
                anchors.fill: parent
                cursorShape: Qt.PointingHandCursor
                onClicked: if (modeChip.modelData && modeChip.modelData.id) root.runCtl(["mode", String(modeChip.modelData.id)])
              }
            }
          }
        }
      }

      // Language & Model Selector
      ColumnLayout {
        Layout.fillWidth: true
        spacing: Style.space(5)

        RowLayout {
          Layout.fillWidth: true
          AsrUi.PlainText {
            text: strings.t("section.language") + " · " + root.modelId
            font.pixelSize: Style.font.caption
            font.bold: true
            color: root.mutedColor
            Layout.fillWidth: true
          }

          AsrUi.PlainText {
            text: root.modelsExpanded
              ? strings.t("action.hideModels")
              : strings.t("action.manageModels").arg(Commons.I18n.formatNumber(root.installedModelCount()))
            font.pixelSize: Style.font.caption
            color: Commons.Color.accent
            MouseArea {
              anchors.fill: parent
              cursorShape: Qt.PointingHandCursor
              onClicked: root.modelsExpanded = !root.modelsExpanded
            }
          }
        }

        Flow {
          Layout.fillWidth: true
          spacing: Style.space(5)

          // Auto-detect chip (TinyLID)
          Rectangle {
            id: autoLangChip
            readonly property bool selected: root.language.toLowerCase() === "auto"
            width: autoLangLbl.implicitWidth + Style.space(14)
            height: Style.space(22)
            radius: Style.space(5)
            color: autoLangChip.selected ? Util.alpha(Commons.Color.accent, 0.22) : root.pillBg
            border.width: autoLangChip.selected ? 1 : 0
            border.color: Commons.Color.accent

            AsrUi.PlainText {
              id: autoLangLbl
              anchors.centerIn: parent
              text: "\u{F05CA} " + strings.t("label.autoLang")
              font.pixelSize: Style.font.caption
              font.bold: autoLangChip.selected
              color: autoLangChip.selected ? Commons.Color.accent : Commons.Color.popups.text
            }

            MouseArea {
              anchors.fill: parent
              cursorShape: Qt.PointingHandCursor
              onClicked: root.runCtl(["set", "language", "auto"])
            }
          }

          Repeater {
            model: root.loadedLanguages
            Rectangle {
              id: langChip
              required property string modelData
              readonly property bool selected: root.language.toLowerCase() === modelData.toLowerCase()
              width: langChipLbl.implicitWidth + Style.space(12)
              height: Style.space(22)
              radius: Style.space(5)
              color: langChip.selected ? Util.alpha(Commons.Color.accent, 0.22) : root.pillBg
              border.width: langChip.selected ? 1 : 0
              border.color: Commons.Color.accent

              AsrUi.PlainText {
                id: langChipLbl
                anchors.centerIn: parent
                text: langChip.modelData.toUpperCase()
                font.pixelSize: Style.font.caption
                font.bold: langChip.selected
                color: langChip.selected ? Commons.Color.accent : Commons.Color.popups.text
              }

              MouseArea {
                anchors.fill: parent
                cursorShape: Qt.PointingHandCursor
                onClicked: root.runCtl(["set", "language", modelData])
              }
            }
          }
        }

        // Expandable Model Manager
        Flickable {
          visible: root.modelsExpanded
          Layout.fillWidth: true
          Layout.preferredHeight: Math.min(Style.space(160), modelListCol.implicitHeight)
          contentWidth: width
          contentHeight: modelListCol.implicitHeight
          clip: true
          boundsBehavior: Flickable.StopAtBounds

          ColumnLayout {
            id: modelListCol
            width: parent.width
            spacing: Style.space(4)

            Repeater {
              model: root.modelCatalog
              Rectangle {
                required property var modelData
                Layout.fillWidth: true
                height: Style.space(28)
                radius: Style.space(5)
                color: modelData && modelData.active ? Util.alpha(Commons.Color.accent, 0.14) : root.subtleBg

                RowLayout {
                  anchors.fill: parent
                  anchors.leftMargin: Style.space(8)
                  anchors.rightMargin: Style.space(6)
                  spacing: Style.space(6)

                  AsrUi.PlainText {
                    text: modelData ? (String(modelData.id) + " · " + Commons.I18n.formatNumber(Number(modelData.sizeMib || 0), 1) + " MiB") : ""
                    font.pixelSize: Style.font.caption
                    font.bold: Boolean(modelData && modelData.active)
                    color: (modelData && modelData.active) ? Commons.Color.accent : Commons.Color.popups.text
                    Layout.fillWidth: true
                  }

                  Rectangle {
                    visible: Boolean(modelData && !modelData.installed)
                    width: dlBtnLbl.implicitWidth + Style.space(12)
                    height: Style.space(20)
                    radius: Style.space(4)
                    color: root.pillBg
                    AsrUi.PlainText {
                      id: dlBtnLbl
                      anchors.centerIn: parent
                      text: "\u{F01DA} " + strings.t("action.install")
                      font.pixelSize: Style.font.caption
                      color: Commons.Color.accent
                    }
                    MouseArea {
                      anchors.fill: parent
                      enabled: !root.isDownloading
                      cursorShape: Qt.PointingHandCursor
                      onClicked: if (modelData && modelData.id) root.runCtl(["models", "download", String(modelData.id), "--async"])
                    }
                  }

                  Rectangle {
                    visible: Boolean(modelData && modelData.installed && !modelData.active)
                    width: useBtnLbl.implicitWidth + Style.space(12)
                    height: Style.space(20)
                    radius: Style.space(4)
                    color: root.pillBg
                    AsrUi.PlainText {
                      id: useBtnLbl
                      anchors.centerIn: parent
                      text: strings.t("action.use")
                      font.pixelSize: Style.font.caption
                      color: Commons.Color.popups.text
                    }
                    MouseArea {
                      anchors.fill: parent
                      cursorShape: Qt.PointingHandCursor
                      onClicked: if (modelData && modelData.id) root.runCtl(["models", "select", String(modelData.id)])
                    }
                  }

                  AsrUi.PlainText {
                    visible: Boolean(modelData && modelData.installed && modelData.active)
                    text: "\u{F012C}"
                    font.pixelSize: Style.font.caption
                    color: Commons.Color.accent
                  }
                }
              }
            }
          }
        }
      }

      Rectangle { Layout.fillWidth: true; height: 1; color: root.dividerColor }

      // Output & Behavior Controls
      ColumnLayout {
        Layout.fillWidth: true
        spacing: Style.space(6)

        AsrUi.PlainText {
          text: strings.t("section.output")
          font.pixelSize: Style.font.caption
          font.bold: true
          color: root.mutedColor
        }

        // Delivery Mode Chips
        RowLayout {
          Layout.fillWidth: true
          spacing: Style.space(4)

          Repeater {
            model: root.outputPresets
            Rectangle {
              id: outputChip
              required property var modelData
              readonly property bool selected: root.outputMode === modelData.id
              Layout.fillWidth: true
              height: Style.space(22)
              radius: Style.space(5)
              color: outputChip.selected ? Util.alpha(Commons.Color.accent, 0.22) : root.pillBg

              AsrUi.PlainText {
                anchors.centerIn: parent
                text: strings.t(outputChip.modelData.labelKey)
                font.pixelSize: Style.font.caption
                font.bold: outputChip.selected
                color: outputChip.selected ? Commons.Color.accent : Commons.Color.popups.text
              }

              MouseArea {
                anchors.fill: parent
                cursorShape: Qt.PointingHandCursor
                onClicked: root.runCtl(["set", "output", outputChip.modelData.id])
              }
            }
          }
        }

        // Mic Boost Row
        RowLayout {
          Layout.fillWidth: true
          spacing: Style.space(6)

          AsrUi.PlainText {
            text: strings.t("label.micBoost")
            font.pixelSize: Style.font.caption
            Layout.fillWidth: true
          }

          Row {
            spacing: Style.space(4)
            Repeater {
              model: root.gainPresets
              Rectangle {
                id: gainChip
                required property int modelData
                readonly property bool selected: Math.round(root.inputGainDb) === modelData
                width: gainLbl.implicitWidth + Style.space(10)
                height: Style.space(20)
                radius: Style.space(4)
                color: gainChip.selected ? Util.alpha(Commons.Color.accent, 0.22) : root.pillBg

                AsrUi.PlainText {
                  id: gainLbl
                  anchors.centerIn: parent
                  text: gainChip.modelData === 0 ? "0dB" : ("+" + Commons.I18n.formatNumber(gainChip.modelData) + "dB")
                  font.pixelSize: Style.font.caption
                  color: gainChip.selected ? Commons.Color.accent : Commons.Color.popups.text
                }

                MouseArea {
                  anchors.fill: parent
                  cursorShape: Qt.PointingHandCursor
                  onClicked: root.runCtl(["set", "gain", String(gainChip.modelData)])
                }
              }
            }
          }
        }

        // Auto Gain (AGC) Toggle
        RowLayout {
          Layout.fillWidth: true
          AsrUi.PlainText {
            text: strings.t("label.autoGain")
            font.pixelSize: Style.font.caption
            Layout.fillWidth: true
          }
          InlineSwitch {
            checked: root.autoGain
            onToggled: root.runCtl(["set", "agc", root.autoGain ? "false" : "true"])
          }
        }

        // Debug Spectrogram Toggle
        RowLayout {
          Layout.fillWidth: true
          AsrUi.PlainText {
            text: strings.t("label.debugSpectrogram")
            font.pixelSize: Style.font.caption
            Layout.fillWidth: true
          }
          InlineSwitch {
            checked: root.debugMode
            onToggled: root.runCtl(["set", "debug", root.debugMode ? "false" : "true"])
          }
        }

        // Silence Auto-Stop Row
        RowLayout {
          Layout.fillWidth: true
          spacing: Style.space(6)

          AsrUi.PlainText {
            text: strings.t("label.autoStop")
            font.pixelSize: Style.font.caption
            Layout.fillWidth: true
          }

          Row {
            spacing: Style.space(4)
            Repeater {
              model: root.silencePresets
              Rectangle {
                id: silChip
                required property int modelData
                readonly property bool selected: root.autoStopSilenceSecs === modelData
                width: silLbl.implicitWidth + Style.space(10)
                height: Style.space(20)
                radius: Style.space(4)
                color: silChip.selected ? Util.alpha(Commons.Color.accent, 0.22) : root.pillBg

                AsrUi.PlainText {
                  id: silLbl
                  anchors.centerIn: parent
                  text: silChip.modelData === 0 ? strings.t("label.off") : (Commons.I18n.formatNumber(silChip.modelData) + "s")
                  font.pixelSize: Style.font.caption
                  color: silChip.selected ? Commons.Color.accent : Commons.Color.popups.text
                }

                MouseArea {
                  anchors.fill: parent
                  cursorShape: Qt.PointingHandCursor
                  onClicked: root.runCtl(["set", "auto-stop", String(silChip.modelData)])
                }
              }
            }
          }
        }

        // Floating HUD Toggle
        RowLayout {
          Layout.fillWidth: true
          AsrUi.PlainText {
            text: strings.t("label.floatingHud")
            font.pixelSize: Style.font.caption
            Layout.fillWidth: true
          }
          InlineSwitch {
            checked: root.daemonShowHud
            onToggled: root.runCtl(["set", "hud", root.daemonShowHud ? "false" : "true"])
          }
        }

        // Completion Notification Toggle
        RowLayout {
          Layout.fillWidth: true
          AsrUi.PlainText {
            text: strings.t("label.notifications")
            font.pixelSize: Style.font.caption
            Layout.fillWidth: true
          }
          InlineSwitch {
            checked: root.notifyOnComplete
            onToggled: root.runCtl(["set", "notify", root.notifyOnComplete ? "false" : "true"])
          }
        }
      }

      Rectangle { Layout.fillWidth: true; height: 1; color: root.dividerColor }

      // Recent Transcriptions History
      ColumnLayout {
        Layout.fillWidth: true
        spacing: Style.space(5)

        RowLayout {
          Layout.fillWidth: true
          AsrUi.PlainText {
            text: strings.t("section.history")
            font.pixelSize: Style.font.caption
            font.bold: true
            color: root.mutedColor
            Layout.fillWidth: true
          }
          AsrUi.PlainText {
            visible: root.historyItems.length > 0
            text: strings.t("action.clear")
            font.pixelSize: Style.font.caption
            color: root.mutedColor
            MouseArea {
              anchors.fill: parent
              cursorShape: Qt.PointingHandCursor
              onClicked: root.runCtl(["history", "clear"])
            }
          }
        }

        AsrUi.PlainText {
          visible: root.historyItems.length === 0
          Layout.fillWidth: true
          text: strings.t("label.emptyHistory").arg(root.shortcutLabel)
          font.pixelSize: Style.font.caption
          color: root.mutedColor
          wrapMode: Text.Wrap
        }

        ColumnLayout {
          visible: root.historyItems.length > 0
          Layout.fillWidth: true
          spacing: Style.space(4)

          Repeater {
            model: root.historyItems.slice(0, 4)
            Rectangle {
              required property var modelData
              Layout.fillWidth: true
              implicitHeight: histCol.implicitHeight + Style.space(10)
              radius: Style.space(6)
              color: histArea.containsMouse ? root.pillBg : root.subtleBg

              ColumnLayout {
                id: histCol
                anchors.fill: parent
                anchors.margins: Style.space(6)
                spacing: Style.space(2)

                AsrUi.PlainText {
                  Layout.fillWidth: true
                  text: modelData ? String(modelData.text || "") : ""
                  font.pixelSize: Style.font.caption
                  maximumLineCount: 2
                  wrapMode: Text.Wrap
                }

                RowLayout {
                  Layout.fillWidth: true
                  AsrUi.PlainText {
                    text: modelData
                      ? (String(modelData.modeId || "default") + " · " + String(modelData.language || "").toUpperCase() + " · " + Commons.I18n.formatNumber(Number(modelData.durationSecs || 0), 1) + "s")
                      : ""
                    font.pixelSize: Style.font.caption
                    color: root.mutedColor
                    Layout.fillWidth: true
                  }
                  AsrUi.PlainText {
                    text: (modelData && root.copiedEntryId === modelData.id) ? strings.t("label.copied") : "\u{F018F}"
                    font.pixelSize: Style.font.caption
                    color: (modelData && root.copiedEntryId === modelData.id) ? Commons.Color.accent : root.mutedColor
                  }
                }
              }

              MouseArea {
                id: histArea
                anchors.fill: parent
                hoverEnabled: true
                cursorShape: Qt.PointingHandCursor
                onClicked: {
                  if (modelData && modelData.id) {
                    root.runCtl(["history", "copy", String(modelData.id)])
                    root.markCopied(String(modelData.id))
                  }
                }
              }
            }
          }
        }
      }

      Rectangle { Layout.fillWidth: true; height: 1; color: root.dividerColor }

      // Footer: Shortcut hint, custom vocab count & version
      RowLayout {
        Layout.fillWidth: true
        spacing: Style.space(8)

        AsrUi.PlainText {
          text: "\u{F030C} " + root.shortcutLabel
          font.pixelSize: Style.font.caption
          color: root.mutedColor
          Layout.fillWidth: true
        }

        AsrUi.PlainText {
          visible: root.vocabCount > 0 || root.replacementCount > 0
          text: strings.t("label.vocabCount")
            .arg(Commons.I18n.formatNumber(root.vocabCount))
            .arg(Commons.I18n.formatNumber(root.replacementCount))
          font.pixelSize: Style.font.caption
          color: root.mutedColor
        }

        AsrUi.PlainText {
          text: "v" + root.daemonVersion
          font.pixelSize: Style.font.caption
          color: root.mutedColor
        }
      }
    }
  }
}
