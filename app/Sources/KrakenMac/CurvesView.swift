import Charts
import SwiftUI

/// Edit the fan and pump curves on a copy of the config; Apply sends it.
struct CurvesView: View {
    @ObservedObject var model: AppModel
    @State private var draft: Config?
    /// The config the draft started from.
    @State private var base: Config?
    @State private var channel = Channel.fan
    @State private var error: String?
    @State private var applying = false

    enum Channel: String, CaseIterable {
        case fan = "Fans"
        case pump = "Pump"
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Picker("", selection: $channel) {
                ForEach(Channel.allCases, id: \.self) { Text($0.rawValue).tag($0) }
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .frame(width: 200)

            if draft != nil {
                let floor = channel == .fan ? Floor.fan : Floor.pump
                CurveChart(
                    title: "By CPU temperature",
                    points: curves.cpu,
                    range: 20...100,
                    floor: floor,
                    current: model.status?.readings.cpu
                )
                CurveChart(
                    title: "By liquid temperature",
                    points: curves.liquid,
                    range: 20...60,
                    floor: floor,
                    current: model.status?.readings.liquid
                )
                Text(
                    "The \(channel == .fan ? "fans run" : "pump runs") at the higher of the two curves, "
                        + "never below \(Int(floor)) % (shaded). Drag points to move them, click empty space "
                        + "to add one. The liquid curve is also stored in the cooler, so it keeps working "
                        + "if the service stops."
                )
                .font(.caption)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            } else {
                Text("Waiting for the service…").foregroundStyle(.secondary)
            }

            if let error {
                Text(error).font(.caption).foregroundStyle(.red)
            }

            HStack {
                Button("Restore Defaults") { restoreDefaults() }
                    .help("Load the built-in \(channel.rawValue.lowercased()) curves; Apply to keep them")
                Spacer()
                Button("Revert") { load(model.config) }
                    .disabled(draft == base)
                Button("Apply") { apply() }
                    .keyboardShortcut(.defaultAction)
                    .disabled(draft == base || draft == nil || applying)
            }
        }
        .padding(18)
        .frame(width: 560)
        .onAppear { load(model.config) }
        .onChange(of: model.config) { config in
            // Follow outside changes unless there are unsaved edits.
            if draft == base { load(config) }
        }
    }

    private var curves: Binding<Curves> {
        Binding(
            get: {
                guard let draft else { return Curves(cpu: [], liquid: []) }
                return channel == .fan ? draft.fan : draft.pump
            },
            set: { new in
                if channel == .fan { draft?.fan = new } else { draft?.pump = new }
            }
        )
    }

    private func load(_ config: Config?) {
        draft = config
        base = config
        error = nil
    }

    /// Put the default curves of the shown channel in the draft.
    private func restoreDefaults() {
        let shown = channel
        model.defaults { defaults, message in
            error = message
            guard let defaults else { return }
            if shown == .fan { draft?.fan = defaults.fan } else { draft?.pump = defaults.pump }
        }
    }

    private func apply() {
        guard let draft else { return }
        applying = true
        model.apply(draft) { message in
            applying = false
            error = message
            if message == nil { base = draft }
        }
    }
}

/// One curve with draggable points.
struct CurveChart: View {
    let title: String
    @Binding var points: [CurvePoint]
    let range: ClosedRange<Double>
    let floor: Double
    let current: Double?

    @State private var selected: Int?
    @State private var drag: DragTarget?

    private enum DragTarget: Equatable {
        case point(Int)
        case empty
    }

    private static let maxPoints = 16
    private static let hitRadius: CGFloat = 14

    /// The axis covers the default range and any point outside it.
    private var domain: ClosedRange<Double> {
        let temps = points.map(\.temp)
        return min(range.lowerBound, temps.min() ?? range.lowerBound)...max(
            range.upperBound, temps.max() ?? range.upperBound)
    }

    /// The curve as the daemon applies it: flat before the first point and
    /// after the last.
    private var line: [CurvePoint] {
        guard let first = points.first, let last = points.last else { return [] }
        return [CurvePoint(temp: domain.lowerBound, duty: first.duty)] + points
            + [CurvePoint(temp: domain.upperBound, duty: last.duty)]
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text(title).font(.headline)
                Spacer()
                if let i = selected, points.indices.contains(i) {
                    Text("\(Int(points[i].temp)) °C → \(Int(points[i].duty)) %")
                        .monospacedDigit()
                        .foregroundStyle(.secondary)
                    Button("Remove") {
                        points.remove(at: i)
                        selected = nil
                    }
                    .disabled(points.count <= 1)
                }
            }
            Chart {
                RectangleMark(
                    xStart: .value("°C", domain.lowerBound),
                    xEnd: .value("°C", domain.upperBound),
                    yStart: .value("%", 0),
                    yEnd: .value("%", floor)
                )
                .foregroundStyle(.gray.opacity(0.15))

                if let current, domain.contains(current) {
                    RuleMark(x: .value("Now", current))
                        .foregroundStyle(.orange.opacity(0.7))
                        .lineStyle(StrokeStyle(lineWidth: 1, dash: [4, 3]))
                        .annotation(position: .top, alignment: .center) {
                            Text("now \(Int(current.rounded()))°")
                                .font(.caption2)
                                .foregroundStyle(.orange)
                        }
                }

                ForEach(Array(line.enumerated()), id: \.offset) { _, p in
                    LineMark(x: .value("°C", p.temp), y: .value("%", p.duty))
                        .foregroundStyle(.tint)
                }

                ForEach(Array(points.enumerated()), id: \.offset) { i, p in
                    PointMark(x: .value("°C", p.temp), y: .value("%", p.duty))
                        .symbolSize(i == selected ? 140 : 70)
                        .foregroundStyle(i == selected ? Color.orange : Color.accentColor)
                }
            }
            .chartXScale(domain: domain)
            .chartYScale(domain: 0...100)
            .chartXAxisLabel("°C")
            .chartYAxisLabel("%")
            .chartOverlay { proxy in
                GeometryReader { geo in
                    Rectangle()
                        .fill(.clear)
                        .contentShape(Rectangle())
                        .gesture(gesture(proxy: proxy, geo: geo))
                }
            }
            .frame(height: 190)
        }
    }

    private func gesture(proxy: ChartProxy, geo: GeometryProxy) -> some Gesture {
        DragGesture(minimumDistance: 0)
            .onChanged { value in
                let origin = geo[proxy.plotAreaFrame].origin
                let location = CGPoint(x: value.location.x - origin.x, y: value.location.y - origin.y)
                if drag == nil {
                    if let i = nearest(to: location, proxy: proxy) {
                        drag = .point(i)
                        selected = i
                    } else {
                        drag = .empty
                    }
                }
                guard case .point(let i) = drag,
                    let temp: Double = proxy.value(atX: location.x),
                    let duty: Double = proxy.value(atY: location.y)
                else { return }
                move(i, temp: temp, duty: duty)
            }
            .onEnded { value in
                let moved = hypot(value.translation.width, value.translation.height)
                if drag == .empty, moved < 3 {
                    let origin = geo[proxy.plotAreaFrame].origin
                    if let temp: Double = proxy.value(atX: value.location.x - origin.x),
                        let duty: Double = proxy.value(atY: value.location.y - origin.y)
                    {
                        add(temp: temp, duty: duty)
                    }
                }
                drag = nil
            }
    }

    private func nearest(to location: CGPoint, proxy: ChartProxy) -> Int? {
        var best: (Int, CGFloat)?
        for (i, p) in points.enumerated() {
            guard let x = proxy.position(forX: p.temp), let y = proxy.position(forY: p.duty) else {
                continue
            }
            let d = hypot(x - location.x, y - location.y)
            if d <= Self.hitRadius, d < (best?.1 ?? .infinity) { best = (i, d) }
        }
        return best?.0
    }

    /// Whole degrees and percent; temperatures stay strictly increasing.
    private func move(_ i: Int, temp: Double, duty: Double) {
        let low = i > 0 ? points[i - 1].temp + 1 : 0
        let high = i < points.count - 1 ? points[i + 1].temp - 1 : 110
        points[i].temp = min(max(temp.rounded(), low, domain.lowerBound), high, domain.upperBound)
        points[i].duty = min(max(duty.rounded(), 0), 100)
    }

    private func add(temp: Double, duty: Double) {
        guard points.count < Self.maxPoints else { return }
        let t = temp.rounded()
        guard !points.contains(where: { $0.temp == t }) else { return }
        let i = points.firstIndex(where: { $0.temp > t }) ?? points.count
        points.insert(CurvePoint(temp: t, duty: min(max(duty.rounded(), 0), 100)), at: i)
        selected = i
    }
}
