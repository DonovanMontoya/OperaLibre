import Foundation

/// Checks the arithmetic the car screen resumes a book with.
///
/// Run it the same way as the other checks here:
/// `swiftc apps/web/ios/Tests/CarLibraryTests.swift apps/web/ios/App/App/CarLibrary.swift apps/web/ios/App/App/StoredRecords.swift apps/web/ios/App/App/ResumeWidgetBook.swift -o /tmp/carlibrary && /tmp/carlibrary`
@main
struct CarLibraryTests {
    static func book(
        status: String = "inProgress",
        positionSeconds: Double,
        durationSeconds: Double? = 3_600
    ) -> CarLibraryBook {
        CarLibraryBook(
            id: "book",
            title: "A Book",
            author: "An Author",
            artworkUrl: nil,
            durationSeconds: durationSeconds,
            positionSeconds: positionSeconds,
            status: status,
            downloaded: true,
            volumeGain: nil,
            tracks: [
                CarLibraryTrack(id: "one", title: "One", url: "file:///one", durationSeconds: 1_200, bookOffsetSeconds: 0),
                CarLibraryTrack(id: "two", title: "Two", url: "file:///two", durationSeconds: 1_200, bookOffsetSeconds: 1_200),
                CarLibraryTrack(id: "three", title: "Three", url: "file:///three", durationSeconds: 1_200, bookOffsetSeconds: 2_400)
            ],
            chapters: []
        )
    }

    static func main() {
        let scope = "server:reader:book"
        let widget = ResumeWidgetBook(identity: ResumeWidgetBook.identity(for: scope), title: "A Book",
                                      author: nil, remaining: nil, percent: nil, artwork: nil)
        let link = widget.resumeURL!
        precondition(ResumeWidgetBook.matches(link, scopeKey: scope))
        precondition(!ResumeWidgetBook.matches(link, scopeKey: "server:reader:next"))
        precondition(!ResumeWidgetBook.matches(link, scopeKey: "server:another-reader:book"))
        precondition(!ResumeWidgetBook.matches(link, scopeKey: "another-server:reader:book"))

        // A whole-book position resolves to the track holding it, at its own
        // offset — the same split the web player makes.
        let target = book(positionSeconds: 1_500).target(atBookPosition: 1_500)
        precondition(target?.trackIndex == 1, "middle position lands in the second track")
        precondition(target?.positionInTrack == 300, "offset is measured from that track's start")

        let first = book(positionSeconds: 0).target(atBookPosition: 0)
        precondition(first?.trackIndex == 0 && first?.positionInTrack == 0, "the start is the first track")

        let boundary = book(positionSeconds: 1_200).target(atBookPosition: 1_200)
        precondition(
            boundary?.trackIndex == 1 && boundary?.positionInTrack == 0,
            "a position exactly on a boundary belongs to the track that begins there"
        )

        // A position past the last track cannot fall off the end of the queue.
        let past = book(positionSeconds: 9_999).target(atBookPosition: 9_999)
        precondition(past?.trackIndex == 2, "a position past the end stays on the last track")

        var empty = book(positionSeconds: 10)
        empty.tracks = []
        precondition(empty.target(atBookPosition: 10) == nil, "a book with no files has nothing to resume")

        // Resuming, as the car does when a book is tapped.
        precondition(book(positionSeconds: 900).resumePositionSeconds == 900, "an unfinished book resumes where it stopped")
        precondition(
            book(status: "finished", positionSeconds: 3_600).resumePositionSeconds == 0,
            "a finished book starts over rather than resuming past its last word"
        )
        precondition(
            book(positionSeconds: 3_599.5).resumePositionSeconds == 0,
            "a position at the very end starts over even before the server calls it finished"
        )
        precondition(
            book(positionSeconds: -5).resumePositionSeconds == 0,
            "a negative position cannot seek behind the start"
        )
        precondition(
            book(positionSeconds: 1_800, durationSeconds: nil).resumePositionSeconds == 1_800,
            "an unknown duration is not treated as a zero-length book"
        )

        // Percentages drive the progress bar on the car's list rows.
        precondition(book(positionSeconds: 1_800).percentComplete == 0.5, "half a book reads as half")
        precondition(book(positionSeconds: 1_800, durationSeconds: nil).percentComplete == nil, "no duration, no bar")
        precondition(book(positionSeconds: 7_200).percentComplete == 1, "an overshoot cannot exceed a full bar")

        // The scope key has to match the one the web player recovers with, or a
        // drive's checkpoint would be filed under a book the app never asks for.
        let snapshot = CarLibrarySnapshot(
            scopePrefix: "server:user",
            playbackRate: 1.5,
            updatedAt: 0,
            books: [book(positionSeconds: 0)]
        )
        precondition(snapshot.recoveryScopeKey(forBookId: "book") == "server:user:book", "scope key is prefix plus book")
        precondition(snapshot.book(withId: "book") != nil, "books are addressable by id")
        precondition(snapshot.book(withId: "missing") == nil, "an unknown id resolves to nothing")

        var drive = CarPlaybackSession(
            bookId: "book", trackId: "two", positionSeconds: 300,
            bookPositionSeconds: 1_500, durationSeconds: 3_600, updatedAt: 10,
            finished: false, intentionalRegression: false
        )
        precondition(snapshot.resuming(book(positionSeconds: 100), sessions: [drive]).resumePositionSeconds == 1_500,
                     "a cold car launch resumes the previous drive without a WebView")
        var afterClockChange = drive
        afterClockChange.updatedAt = drive.updatedAt - 1_000
        afterClockChange.order(after: drive.updatedAt)
        precondition(CarPlaybackSession.remainingAfterAcknowledgement(
            [afterClockChange], acknowledged: [drive.bookId: drive.updatedAt], clearRegressionForBookId: nil
        ).count == 1, "acknowledging a prior checkpoint after clock rollback keeps the new session")
        var rewind = drive
        rewind.updatedAt = 20
        rewind.bookPositionSeconds = 200
        rewind.intentionalRegression = true
        rewind.seenFinishedMark = 1_790_769_600_000
        var advancing = rewind
        advancing.updatedAt = 30
        advancing.bookPositionSeconds = 205
        let retained = CarPlaybackSession.remainingAfterAcknowledgement(
            [advancing, drive], acknowledged: ["book": 20], clearRegressionForBookId: "book"
        )
        precondition(retained.count == 1 && retained[0].updatedAt == 30 &&
                     retained[0].bookPositionSeconds == 205 && !retained[0].intentionalRegression &&
                     retained[0].seenFinishedMark == nil,
                     "a newer checkpoint survives after the acknowledged jump without reusing its reset bypass")
        let unacknowledgedJump = CarPlaybackSession.remainingAfterAcknowledgement(
            [advancing], acknowledged: ["book": 20], clearRegressionForBookId: nil
        )
        precondition(unacknowledgedJump[0].intentionalRegression &&
                     unacknowledgedJump[0].seenFinishedMark == rewind.seenFinishedMark,
                     "an earlier acknowledgement cannot clear a later jump")
        precondition(snapshot.resuming(book(positionSeconds: 100), sessions: [rewind, drive]).resumePositionSeconds == 200,
                     "the newest drive wins even when it deliberately rewound")
        drive.finished = true
        precondition(snapshot.resuming(book(positionSeconds: 100), sessions: [drive]).resumePositionSeconds == 0,
                     "a drive that finished the book restarts it")
        drive.bookId = "other"
        precondition(snapshot.resuming(book(positionSeconds: 100), sessions: [drive]).resumePositionSeconds == 100,
                     "another book's checkpoint cannot change the resume position")
        var newerSnapshot = snapshot
        newerSnapshot.updatedAt = 30
        precondition(newerSnapshot.resuming(book(positionSeconds: 800), sessions: [rewind]).resumePositionSeconds == 800,
                     "a newer library snapshot supersedes an old drive")

        // A session saved in a shape this build cannot read survives every
        // later save, so the drive it holds still reaches the server.
        let saved = try! JSONEncoder().encode([advancing])
        var mixed = try! JSONSerialization.jsonObject(with: saved) as! [Any]
        mixed.append(["bookId": "future", "listenedFrom": "a newer app"])
        var stored = StoredRecordList<CarPlaybackSession>(
            decoding: try! JSONSerialization.data(withJSONObject: mixed)
        )
        precondition(stored.records.count == 1 && stored.records[0].bookPositionSeconds == 205,
                     "readable sessions decode beside an unreadable one")
        stored.records.removeAll()
        let rewritten = try! JSONSerialization.jsonObject(with: stored.encoded()!) as! [[String: String]]
        precondition(rewritten == [["bookId": "future", "listenedFrom": "a newer app"]],
                     "an unreadable session is written back unchanged")
        precondition(StoredRecordList<CarPlaybackSession>(decoding: StoredRecordList<CarPlaybackSession>().encoded()).records.isEmpty,
                     "signing out leaves nothing behind")

        // Siri must restore the last device session without selecting another
        // account's book or silently restarting a completed audiobook.
        precondition(snapshot.audiobookToResume(sessions: [rewind])?.positionSeconds == 200,
                     "Siri restores a recent deliberate rewind")
        precondition(newerSnapshot.audiobookToResume(sessions: [rewind])?.positionSeconds == 0,
                     "a refreshed shelf position supersedes older device progress")
        precondition(CarLibrarySnapshot.empty.audiobookToResume(sessions: [rewind]) == nil,
                     "signed out snapshots cannot resume")
        var siriShelf = snapshot
        var otherBook = book(positionSeconds: 700)
        otherBook.id = "other"
        siriShelf.books.append(otherBook)
        precondition(siriShelf.audiobookToResume(sessions: []) == nil,
                     "multiple in-progress books require a known last session")
        precondition(siriShelf.audiobookToResume(sessions: [rewind])?.id == "book",
                     "last playback identifies a book on an ambiguous shelf")
        var completed = rewind
        completed.finished = true
        precondition(siriShelf.audiobookToResume(sessions: [completed]) == nil,
                     "finishing the latest book does not start a different one")
        completed.finished = false
        completed.bookPositionSeconds = 3_600
        precondition(siriShelf.audiobookToResume(sessions: [completed]) == nil,
                     "an end-of-book checkpoint cannot silently restart")
        siriShelf.books = [empty]
        precondition(siriShelf.audiobookToResume(sessions: []) == nil,
                     "books without audio cannot resume")

        var shelf = snapshot
        shelf.books = [book(positionSeconds: 100), book(status: "notStarted", positionSeconds: 0),
                       book(status: "finished", positionSeconds: 3_600)]
        let groups = shelf.libraryGroups(maximumItemCount: 2)
        precondition(groups.map { $0.0 } == ["Reading", "Not started"], "the shared budget preserves shelf order")
        precondition(groups.reduce(0) { $0 + $1.1.count } == 2, "all sections share one item limit")
        precondition(shelf.libraryGroups(maximumItemCount: 0).isEmpty, "zero capacity produces no sections")

        // The line under each title on the car screen.
        precondition(
            book(positionSeconds: 900).carSubtitle == "An Author · 45m left",
            "an unfinished book says how much is left"
        )
        precondition(
            book(positionSeconds: 0).carSubtitle == "An Author · 1h",
            "an unopened book says how long it is"
        )
        precondition(
            book(status: "finished", positionSeconds: 3_600).carSubtitle == "An Author · Finished",
            "a finished book says so instead of quoting its whole length again"
        )
        var anonymous = book(positionSeconds: 0)
        anonymous.author = nil
        precondition(anonymous.carSubtitle == "1h", "no author, no separator left dangling")

        // Chapter rows are positions in the book, not durations: "under a
        // minute" is not an answer to "where does this chapter start".
        precondition(carTimestampLabel(seconds: 0) == "0:00", "the first chapter starts at zero")
        precondition(carTimestampLabel(seconds: 42) == "0:42", "seconds are padded")
        precondition(carTimestampLabel(seconds: 342.4) == "5:42", "a fractional second rounds to the nearest")
        precondition(carTimestampLabel(seconds: 3_671) == "1:01:11", "past an hour the hour is shown")
        precondition(carTimestampLabel(seconds: -5) == "0:00", "a negative position cannot read as a clock")

        precondition(carDurationLabel(seconds: 3_600) == "1h", "a round hour drops the minutes")
        precondition(carDurationLabel(seconds: 3_660) == "1h 1m", "hours and minutes read together")
        precondition(carDurationLabel(seconds: 59) == "under a minute", "a sliver is not 0m")

        // The car queue never skips a track it cannot open: it plays up to
        // the gap and says which track it stopped before.
        let threeTracks = book(positionSeconds: 0)
        let resolveAll = { (track: CarLibraryTrack) -> String? in track.id }
        let complete = threeTracks.playableRun(from: 0, resolve: resolveAll)
        precondition(complete.items == ["one", "two", "three"], "a fully playable book queues every track")
        precondition(complete.stopsBefore == nil, "a fully playable book has no stopping point")

        let missingMiddle = threeTracks.playableRun(from: 0) { $0.id == "two" ? nil : $0.id }
        precondition(missingMiddle.items == ["one"], "the third track is not queued after a missing second")
        precondition(missingMiddle.stopsBefore?.id == "two", "playback stops before the missing track")

        let missingStart = threeTracks.playableRun(from: 1) { $0.id == "two" ? nil : $0.id }
        precondition(missingStart.items.isEmpty, "an unusable starting track queues nothing")
        precondition(missingStart.stopsBefore?.id == "two", "the unusable starting track is named")

        let fromMiddle = threeTracks.playableRun(from: 1, resolve: resolveAll)
        precondition(fromMiddle.items == ["two", "three"], "the queue starts at the requested track")
        precondition(threeTracks.playableRun(from: 3, resolve: resolveAll).items.isEmpty, "no track past the end")

        // The web snapshot keeps a track it could not resolve, with an empty
        // address, at its place in the book. The same file is checked against
        // the web builder in apps/web/test/carLibrary.test.ts.
        let fixture = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()
            .appendingPathComponent("fixtures/car-library-gap.json")
        guard let data = try? Data(contentsOf: fixture),
              let snapshot = try? JSONDecoder().decode(CarLibrarySnapshot.self, from: data),
              let gapBook = snapshot.book(withId: "book-1") else {
            preconditionFailure("the web snapshot with a missing track decodes")
        }
        precondition(gapBook.tracks.map(\.isAvailable) == [true, false, true], "the missing track is marked, not dropped")
        precondition(gapBook.tracks[2].bookOffsetSeconds == 1_200, "later tracks keep their place in the book")
        precondition(gapBook.serverRevision == "", "an unplayed server book keeps its empty revision through the snapshot")
        let gapRun = gapBook.playableRun(from: 0) { $0.isAvailable ? $0.id : nil }
        precondition(gapRun.items == ["track-1"], "playback stops before the missing track")
        precondition(gapRun.stopsBefore?.title == "Track Two", "the listener is told which track is missing")
        let gapStart = gapBook.target(atBookPosition: 700)
        precondition(gapStart?.trackIndex == 1, "a position inside the missing track lands on it, not the next one")

        // Sessions stored before they carried a base still decode, and the
        // base round-trips to the web player.
        let legacy = #"{"bookId":"book","trackId":"one","positionSeconds":5,"bookPositionSeconds":5,"updatedAt":1,"finished":false,"intentionalRegression":false}"#
        let decoded = try? JSONDecoder().decode(CarPlaybackSession.self, from: Data(legacy.utf8))
        precondition(decoded != nil && decoded?.baseUpdatedAt == nil, "a stored session without a base still loads")
        var based = decoded!
        based.baseUpdatedAt = "1790769600000"
        let encoded = try! JSONEncoder().encode(based)
        let reread = try! JSONDecoder().decode(CarPlaybackSession.self, from: encoded)
        precondition(reread.baseUpdatedAt == "1790769600000", "the recorded base reaches the web player")
        let snapshotBook = #"{"id":"book","title":"A Book","positionSeconds":0,"status":"notStarted","downloaded":true,"tracks":[],"chapters":[],"serverRevision":"1790769600000"}"#
        precondition((try? JSONDecoder().decode(CarLibraryBook.self, from: Data(snapshotBook.utf8)))?.serverRevision
            == "1790769600000", "the snapshot carries the revision native stamps on sessions")
        // A server book with no progress yet carries the empty base, which
        // must stay distinct from a missing one on both legs.
        let unplayedBook = snapshotBook.replacingOccurrences(of: #""serverRevision":"1790769600000""#, with: #""serverRevision":"""#)
        precondition((try? JSONDecoder().decode(CarLibraryBook.self, from: Data(unplayedBook.utf8)))?.serverRevision
            == "", "an unplayed book keeps its empty revision")
        based.baseUpdatedAt = ""
        let emptyBase = try! JSONDecoder().decode(CarPlaybackSession.self, from: try! JSONEncoder().encode(based))
        precondition(emptyBase.baseUpdatedAt == "", "an empty base reaches the web player")

        try! checkLocalReadingStreak()
        try! checkLedgerReadingStreak()
        print("CarLibraryTests passed")
    }

    private static func checkLocalReadingStreak() throws {
        let calendar = Calendar.current
        let today = calendar.startOfDay(for: Date())
        func day(_ offset: Int) -> Date {
            calendar.date(byAdding: .day, value: offset, to: today)!
        }

        var history = ReadingStreakHistory()
        precondition(history.record(seconds: 18, on: day(-2)) == .accumulated)
        let saved = try JSONEncoder().encode(history)
        history = try JSONDecoder().decode(ReadingStreakHistory.self, from: saved)
        precondition(history.record(seconds: 12, on: day(-2)) == .accumulated)
        precondition(history.streak(asOf: day(-2)).current == 0)
        precondition(history.record(seconds: 1, on: day(-2)) == .becameActive)
        precondition(history.record(seconds: 30, on: day(-2)) == .alreadyActive)
        precondition(history.record(seconds: 31, on: day(-1)) == .becameActive)

        let streak = history.streak(asOf: today)
        precondition(streak.current == 2 && streak.longest == 2)
        precondition(streak.activity.count == 28)
        precondition(Array(streak.activity.suffix(3)) == [true, true, false])
        let expired = history.streak(asOf: day(1))
        precondition(expired.current == 0 && expired.longest == 2)
    }

    private static func checkLedgerReadingStreak() throws {
        let calendar = Calendar.current
        let today = calendar.startOfDay(for: Date())
        let day = ReadingStreakHistory.day(today)
        let tomorrow = calendar.date(byAdding: .day, value: 1, to: today)!
        let dayAfter = calendar.date(byAdding: .day, value: 2, to: today)!

        var history = ReadingStreakHistory()
        let yesterday = calendar.date(byAdding: .day, value: -1, to: today)!
        _ = history.record(seconds: 31, on: yesterday)
        let snapshot = ReadingStreakLedger(requestedAt: 2, day: day, current: 56, longest: 56,
                                          activeDays: Set((day - 49)...day))
        precondition(history.updateLedger(snapshot))
        precondition(!history.updateLedger(ReadingStreakLedger(requestedAt: 1, day: day, current: 0,
                                                              longest: 0, activeDays: [])))

        // The app and widget share this encoded snapshot across process launches.
        let saved = try JSONEncoder().encode(history)
        history = try JSONDecoder().decode(ReadingStreakHistory.self, from: saved)
        let synced = history.streak(asOf: today)
        precondition(synced.current == 56 && synced.longest == 56)
        precondition(synced.activity.allSatisfy { $0 })

        let expired = history.streak(asOf: dayAfter)
        precondition(expired.current == 0 && expired.longest == 56)
        _ = history.record(seconds: 31, on: tomorrow)
        let offline = history.streak(asOf: dayAfter)
        precondition(offline.current == 57 && offline.longest == 57)
        precondition(Array(offline.activity.suffix(3)) == [true, true, false])

        let corrected = ReadingStreakLedger(requestedAt: 3, day: day + 1, current: 1, longest: 56,
                                           activeDays: [day])
        precondition(history.updateLedger(corrected))
        let syncedAgain = history.streak(asOf: dayAfter)
        precondition(syncedAgain.current == 0 && syncedAgain.longest == 56)
        precondition(Array(syncedAgain.activity.suffix(3)) == [true, false, false])

        _ = history.record(seconds: 31, on: tomorrow)
        let listenedOfflineOnSyncDay = history.streak(asOf: dayAfter)
        precondition(listenedOfflineOnSyncDay.current == 2)
        precondition(Array(listenedOfflineOnSyncDay.activity.suffix(3)) == [true, true, false])
    }

}
