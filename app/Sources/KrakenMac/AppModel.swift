import Foundation
import ServiceManagement

/// Live state from the service, polled every 2 s. Socket calls run on a
/// background queue; published values change on the main queue.
final class AppModel: ObservableObject {
    @Published private(set) var status: Status?
    @Published private(set) var config: Config?
    @Published private(set) var serviceVersion: String?
    @Published private(set) var problem: ServiceError?
    /// Last failed change, shown until the next successful one.
    @Published var changeError: String?

    private let queue = DispatchQueue(label: "kraken-mac.service")
    private var timer: Timer?

    init() {
        DispatchQueue.main.async { Appearance.current.apply() }
        refresh()
        let timer = Timer(timeInterval: 2, repeats: true) { [weak self] _ in self?.refresh() }
        // .common keeps it running while the menu is open.
        RunLoop.main.add(timer, forMode: .common)
        self.timer = timer
    }

    func refresh() {
        queue.async {
            do {
                let (status, version) = try Service.status()
                let config = try Service.config()
                DispatchQueue.main.async {
                    if self.status != status { self.status = status }
                    if self.config != config { self.config = config }
                    if self.serviceVersion != version { self.serviceVersion = version }
                    if self.problem != nil { self.problem = nil }
                }
            } catch {
                let problem = error as? ServiceError ?? .failed(error.localizedDescription)
                DispatchQueue.main.async {
                    self.problem = problem
                    self.status = nil
                }
            }
        }
    }

    /// Send a new config; `done` gets an error message, or nil on success.
    func apply(_ config: Config, done: ((String?) -> Void)? = nil) {
        change(done: done) { try Service.setConfig(config) }
    }

    /// Fetch the built-in defaults; `done` gets them or an error message.
    func defaults(done: @escaping (Config?, String?) -> Void) {
        queue.async {
            let result = Result { try Service.defaults() }
            DispatchQueue.main.async {
                switch result {
                case .success(let config): done(config, nil)
                case .failure(let error): done(nil, error.localizedDescription)
                }
            }
        }
    }

    func setLcd(brightness: Int? = nil, orientation: Int? = nil) {
        change(done: nil) { try Service.setLcd(brightness: brightness, orientation: orientation) }
    }

    private func change(done: ((String?) -> Void)?, _ action: @escaping () throws -> Void) {
        queue.async {
            var message: String?
            do {
                try action()
            } catch {
                message = error.localizedDescription
            }
            DispatchQueue.main.async {
                self.changeError = message
                done?(message)
                self.refresh()
            }
        }
    }

    // MARK: - Open at login

    var opensAtLogin: Bool {
        SMAppService.mainApp.status == .enabled
    }

    func setOpensAtLogin(_ on: Bool) {
        do {
            if on {
                try SMAppService.mainApp.register()
            } else {
                try SMAppService.mainApp.unregister()
            }
        } catch {
            changeError = "Open at login: \(error.localizedDescription)"
        }
        objectWillChange.send()
    }
}
