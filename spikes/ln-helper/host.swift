// LN Spike Host: registers the LaunchAgent plist in its own Contents/Library/LaunchAgents with
// SMAppService, the way midna-app/src/install.rs does for midnad.
//   lnhost register|unregister|status <plist name>
import Foundation
import ServiceManagement

let args = CommandLine.arguments
guard args.count == 3 else {
    FileHandle.standardError.write("usage: lnhost register|unregister|status <plist name>\n".data(using: .utf8)!)
    exit(2)
}
let svc = SMAppService.agent(plistName: args[2])
func status() -> String {
    switch svc.status {
    case .notRegistered: return "notRegistered"
    case .enabled: return "enabled"
    case .requiresApproval: return "requiresApproval"
    case .notFound: return "notFound"
    @unknown default: return "unknown"
    }
}
do {
    switch args[1] {
    case "register": try svc.register()
    case "unregister": try svc.unregister()
    default: break
    }
    print("\(args[1]) ok; status=\(status())")
} catch {
    print("\(args[1]) failed: \(error) (\((error as NSError).code)); status=\(status())")
    exit(1)
}
