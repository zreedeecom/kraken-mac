import SwiftUI

@main
struct KrakenMacApp: App {
    @StateObject private var model = AppModel()

    var body: some Scene {
        MenuBarExtra {
            MenuView(model: model)
        } label: {
            MenuLabel(model: model)
        }
        .menuBarExtraStyle(.window)

        Window("Fan and Pump Curves", id: "curves") {
            CurvesView(model: model)
        }
        .windowResizability(.contentSize)
    }
}

/// CPU temperature in the menu bar; a warning sign when something is off.
struct MenuLabel: View {
    @ObservedObject var model: AppModel

    var body: some View {
        if let status = model.status, model.problem == nil {
            let warn = !status.connected || status.control != "normal"
            HStack(spacing: 3) {
                Image(systemName: warn ? "exclamationmark.triangle.fill" : "fanblades.fill")
                if let cpu = status.readings.cpu {
                    Text("\(Int(cpu.rounded()))°").monospacedDigit()
                }
            }
        } else {
            Image(systemName: "fanblades")
        }
    }
}
