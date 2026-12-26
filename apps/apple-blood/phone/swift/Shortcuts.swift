import AppIntents
import Foundation

// Shortcuts and Siri read these types out of the built app, which only works for Swift. The words are those of the app before.

private enum AudiobookShortcutError: LocalizedError {
    case noAudiobook

    var errorDescription: String? {
        "Open OperaLibre and start an audiobook first, then ask me to resume it."
    }
}

struct ResumeAudiobookIntent: AudioPlaybackIntent {
    static var title: LocalizedStringResource = "Resume Audiobook"
    static var description = IntentDescription("Resume your current audiobook in OperaLibre.")
    static var openAppWhenRun: Bool = false

    @MainActor
    func perform() async throws -> some IntentResult {
        guard opera_resume() == 1 else { throw AudiobookShortcutError.noAudiobook }
        return .result()
    }
}

struct AudiobookShortcuts: AppShortcutsProvider {
    static var appShortcuts: [AppShortcut] {
        AppShortcut(
            intent: ResumeAudiobookIntent(),
            phrases: [
                "Resume \(.applicationName)",
                "Resume my audiobook in \(.applicationName)",
                "Resume my book in \(.applicationName)",
                "Continue my audiobook in \(.applicationName)",
                "Play my audiobook in \(.applicationName)"
            ],
            shortTitle: "Resume Audiobook",
            systemImageName: "play.fill"
        )
    }
}
