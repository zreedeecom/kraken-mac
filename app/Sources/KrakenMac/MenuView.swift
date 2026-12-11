import AppKit
import SwiftUI

struct MenuView: View {
    @ObservedObject var model: AppModel
    @Environment(\.openWindow) private var openWindow
    @AppStorage(Appearance.key) private var appearance = Appearance.system

    private var versions: String {
        let app = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String
        var text = "kraken-mac app \(app ?? "dev")"
        if let service = model.serviceVersion { text += " · service \(service)" }
        return text
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            if let problem = model.problem {
                ProblemView(problem: problem)
            } else if let status = model.status {
                StatusView(status: status)
            } else {
                Text("Connecting…").foregroundStyle(.secondary)
            }

            if model.problem == nil, let config = model.config {
                Divider()
                ScreenSettings(model: model, config: config)
            }

            if let error = model.changeError {
                Text(error)
                    .font(.caption)
                    .foregroundStyle(.red)
                    .fixedSize(horizontal: false, vertical: true)
            }

            Divider()
            Picker("Appearance", selection: $appearance) {
                ForEach(Appearance.allCases, id: \.self) { Text($0.label).tag($0) }
            }
            .pickerStyle(.segmented)
            .onChange(of: appearance) { $0.apply() }

            HStack {
                Button("Curves…") {
                    openWindow(id: "curves")
                    NSApp.activate(ignoringOtherApps: true)
                }
                .disabled(model.config == nil)
                Spacer()
                Toggle(
                    "Open at login",
                    isOn: Binding(get: { model.opensAtLogin }, set: { model.setOpensAtLogin($0) })
                )
                .toggleStyle(.checkbox)
                .font(.caption)
                Button("Quit") { NSApp.terminate(nil) }
            }
            Text(versions)
                .font(.caption2)
                .foregroundStyle(.tertiary)
        }
        .padding(14)
        .frame(width: 330)
    }
}

struct ProblemView: View {
    let problem: ServiceError

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Label(problem.localizedDescription, systemImage: "exclamationmark.triangle.fill")
                .foregroundStyle(.orange)
                .fixedSize(horizontal: false, vertical: true)
            if problem == .notRunning {
                Text("Install it from the repository folder:")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                Text("sudo ./target/release/kraken-mac install")
                    .font(.caption.monospaced())
                    .textSelection(.enabled)
            }
        }
    }
}

struct StatusView: View {
    let status: Status

    var body: some View {
        let r = status.readings
        VStack(alignment: .leading, spacing: 8) {
            if !status.connected {
                Label("Kraken not connected", systemImage: "cable.connector.slash")
                    .foregroundStyle(.orange)
            } else if status.control == "emergency" {
                Label("Emergency: running at 100 %", systemImage: "flame.fill")
                    .foregroundStyle(.red)
            } else if status.control == "no_cpu_sensor" {
                Label("CPU temperature unavailable: running at 100 %", systemImage: "thermometer")
                    .foregroundStyle(.orange)
            }
            Grid(alignment: .leading, horizontalSpacing: 16, verticalSpacing: 4) {
                row("CPU", temperature(r.cpu))
                if let gpu = r.gpu { row("GPU", temperature(gpu)) }
                row("Liquid", temperature(r.liquid))
                row("Pump", speed(r.pumpRpm, r.pumpDuty))
                row("Fans", speed(r.fanRpm, r.fanDuty))
            }
        }
    }

    private func row(_ label: String, _ value: String) -> some View {
        GridRow {
            Text(label).foregroundStyle(.secondary)
            Text(value).monospacedDigit()
        }
    }

    private func temperature(_ t: Double?) -> String {
        t.map { String(format: "%.1f °C", $0) } ?? "–"
    }

    private func speed(_ rpm: Int?, _ duty: Int?) -> String {
        guard let rpm, let duty else { return "–" }
        return "\(rpm) rpm · \(duty) %"
    }
}

/// LCD mode, readings, brightness and orientation.
struct ScreenSettings: View {
    @ObservedObject var model: AppModel
    let config: Config
    @State private var brightness: Double?

    private var lcd: LcdConfig { config.lcd }
    private var main: Field { lcd.fields.first ?? .cpu }
    private var secondary: [Field] { Array(lcd.fields.dropFirst()) }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Pump screen").font(.headline)
            Picker("Show", selection: Binding(get: { lcd.mode }, set: { setMode($0) })) {
                ForEach(LcdMode.allCases, id: \.self) { Text($0.label).tag($0) }
            }
            .pickerStyle(.segmented)

            if lcd.mode == .dashboard {
                Picker("Main reading", selection: Binding(get: { main }, set: { setMain($0) })) {
                    ForEach(Field.allCases) { Text($0.label).tag($0) }
                }
                Text("Also show (up to 4)").font(.caption).foregroundStyle(.secondary)
                LazyVGrid(columns: [GridItem(.flexible()), GridItem(.flexible())], alignment: .leading) {
                    ForEach(Field.allCases.filter { $0 != main }) { field in
                        Toggle(field.label, isOn: Binding(
                            get: { secondary.contains(field) },
                            set: { toggle(field, $0) }
                        ))
                        .toggleStyle(.checkbox)
                        .font(.caption)
                        .disabled(!secondary.contains(field) && secondary.count >= 4)
                    }
                }
            }

            if let current = model.status?.lcdBrightness {
                HStack {
                    Text("Brightness")
                    Slider(
                        value: Binding(
                            get: { brightness ?? Double(current) },
                            set: { brightness = $0 }
                        ),
                        in: 0...100,
                        step: 5
                    ) { editing in
                        if !editing, let value = brightness {
                            model.setLcd(brightness: Int(value))
                            brightness = nil
                        }
                    }
                    Text("\(Int(brightness ?? Double(current))) %")
                        .monospacedDigit()
                        .frame(width: 40, alignment: .trailing)
                }
            }

            if let orientation = model.status?.lcdOrientation {
                Picker(
                    "Rotation",
                    selection: Binding(get: { orientation }, set: { model.setLcd(orientation: $0) })
                ) {
                    ForEach([0, 90, 180, 270], id: \.self) { Text("\($0)°").tag($0) }
                }
                .pickerStyle(.segmented)
            }
        }
    }

    private func save(_ fields: [Field]? = nil, mode: LcdMode? = nil) {
        var new = config
        if let fields { new.lcd.fields = fields }
        if let mode { new.lcd.mode = mode }
        model.apply(new)
    }

    private func setMode(_ mode: LcdMode) {
        save(mode: mode)
    }

    /// The new main reading swaps places with the old one if it was shown.
    private func setMain(_ field: Field) {
        var fields = lcd.fields
        if let i = fields.firstIndex(of: field) {
            fields.swapAt(0, i)
        } else {
            fields[0] = field
        }
        save(fields)
    }

    /// Newly ticked readings take the next free slot.
    private func toggle(_ field: Field, _ on: Bool) {
        var fields = lcd.fields
        if on {
            fields.append(field)
        } else {
            fields.removeAll { $0 == field }
        }
        save(Array(fields.prefix(5)))
    }
}
