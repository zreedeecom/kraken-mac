import Foundation

// Mirrors of the daemon's JSON (snake_case on the wire).

struct Readings: Codable, Equatable {
    var cpu: Double?
    var gpu: Double?
    var liquid: Double?
    var fanRpm: Int?
    var pumpRpm: Int?
    var fanDuty: Int?
    var pumpDuty: Int?
}

struct Status: Codable, Equatable {
    var connected: Bool
    var firmware: String?
    var readings: Readings
    var cpuSensor: String?
    var targetPump: Int?
    var targetFan: Int?
    /// "normal", "no_cpu_sensor" or "emergency".
    var control: String
    var lcdBrightness: Int?
    var lcdOrientation: Int?
    var updated: Int
}

struct Config: Codable, Equatable {
    var intervalSecs: Double
    var cpuSensor: String
    var cpuEmergencyC: Double
    var liquidEmergencyC: Double
    var fan: Curves
    var pump: Curves
    var lcd: LcdConfig
}

struct Curves: Codable, Equatable {
    var cpu: [CurvePoint]
    var liquid: [CurvePoint]
}

/// A `[temperature °C, duty %]` pair.
struct CurvePoint: Codable, Equatable {
    var temp: Double
    var duty: Double

    init(temp: Double, duty: Double) {
        self.temp = temp
        self.duty = duty
    }

    init(from decoder: Decoder) throws {
        var c = try decoder.unkeyedContainer()
        temp = try c.decode(Double.self)
        duty = try c.decode(Double.self)
    }

    func encode(to encoder: Encoder) throws {
        var c = encoder.unkeyedContainer()
        try c.encode(temp)
        try c.encode(duty)
    }
}

struct LcdConfig: Codable, Equatable {
    var mode: LcdMode
    var fields: [Field]
}

enum LcdMode: String, Codable, CaseIterable {
    case dashboard, liquid, off

    var label: String {
        switch self {
        case .dashboard: return "Dashboard"
        case .liquid: return "Built-in"
        case .off: return "Off"
        }
    }
}

enum Field: String, Codable, CaseIterable, Identifiable {
    case cpu, liquid, gpu
    case pumpRpm = "pump_rpm"
    case fanRpm = "fan_rpm"
    case pumpDuty = "pump_duty"
    case fanDuty = "fan_duty"

    var id: String { rawValue }

    var label: String {
        switch self {
        case .cpu: return "CPU temperature"
        case .liquid: return "Liquid temperature"
        case .gpu: return "GPU temperature"
        case .pumpRpm: return "Pump speed (rpm)"
        case .fanRpm: return "Fan speed (rpm)"
        case .pumpDuty: return "Pump duty (%)"
        case .fanDuty: return "Fan duty (%)"
        }
    }
}

/// Floors the daemon enforces (the firmware defaults).
enum Floor {
    static let pump = 30.0
    static let fan = 20.0
}
