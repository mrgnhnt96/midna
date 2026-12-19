// midna-transcribe <audio file>: writes what's said in it, on this Mac (crates/midna-app/src/audio.rs
// runs it). One line of JSON for each thing said, [[start, end, "word"], …] in seconds, then
// "done"; or "too old" before macOS 26. Any other ending is a failure, with the reason on stderr.
import AVFoundation
import Foundation
import Speech

@main struct Transcribe {
  static func main() async {
    guard CommandLine.arguments.count == 2 else { fail("usage: midna-transcribe <audio file>") }
    guard #available(macOS 26, *) else { return line("too old") }
    do {
      try await run(URL(fileURLWithPath: CommandLine.arguments[1]))
      line("done")
    } catch {
      fail("\(error)")
    }
  }

  @available(macOS 26, *)
  static func run(_ file: URL) async throws {
    let audio = try AVAudioFile(forReading: file)
    // This Mac's language, else English.
    var locale = await SpeechTranscriber.supportedLocale(equivalentTo: Locale.current)
    if locale == nil { locale = await SpeechTranscriber.supportedLocale(equivalentTo: Locale(identifier: "en_US")) }
    guard SpeechTranscriber.isAvailable, let locale else { fail("not available on this Mac") }
    let speech = SpeechTranscriber(locale: locale, transcriptionOptions: [], reportingOptions: [], attributeOptions: [.audioTimeRange])
    // The first time, macOS fetches the language's model; after that it's on this Mac.
    if let request = try await AssetInventory.assetInstallationRequest(supporting: [speech]) {
      try await request.downloadAndInstall()
    }
    let analyzer = SpeechAnalyzer(modules: [speech])
    let results = Task {
      for try await result in speech.results {
        var words: [[Any]] = []
        for run in result.text.runs {
          guard let time = run.audioTimeRange else { continue }
          words.append([time.start.seconds, time.end.seconds, String(result.text[run.range].characters)])
        }
        if !words.isEmpty { line(words) }
      }
    }
    if let last = try await analyzer.analyzeSequence(from: audio) {
      try await analyzer.finalizeAndFinish(through: last)
    } else {
      await analyzer.cancelAndFinishNow()
    }
    try await results.value
  }

  static func line(_ value: Any) {
    guard let json = try? JSONSerialization.data(withJSONObject: value, options: .fragmentsAllowed) else { return }
    FileHandle.standardOutput.write(json + Data("\n".utf8))
  }

  static func fail(_ why: String) -> Never {
    FileHandle.standardError.write(Data((why + "\n").utf8))
    exit(1)
  }
}
