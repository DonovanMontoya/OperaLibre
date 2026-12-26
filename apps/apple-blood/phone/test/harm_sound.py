PACKAGE, FILE = "phone/unkind", "phone/sound/player.blood"
HARMS = [
    ("believes AVPlayer during a seek", "if !p.settled { return p.goal }\n    let .Some(at) = true_seconds(claimed)", "let .Some(at) = true_seconds(claimed)"),
    ("believes a sudden zero", "if at < 0.01 && p.last >= 1.0 { p.last } else { at }", "at"),
    ("notes places of clips", "if p.clip || !p.open { return .None }\n    let (Option.Some(scope)", "if !p.open { return .None }\n    let (Option.Some(scope)"),
    ("does not note where the clock came to rest", "let _ = p.note(p.has_come_to_rest(), .None, .None)", "let _ = p.note(false, .None, .None)"),
    ("does not note on pausing", "let r = p.note(true, .Some(at), .None)\n    p.show()\n    r", "p.show()\n    .None"),
    ("seeks once only", "if s.left > 1 {", "if s.left > 9 {"),
    ("takes a failed first seek for arrived", "if !reached { p.car = .None; p.broke(item, UNREACHED); return }", ""),
    ("passes over a missing track", "for k in p.at + 1..std.num.max(i + 1, p.at + 1) { if Deck.readiness(p.items[k]) == .Failed { p.retry_track(k); return } }", ""),
    ("forgets the background task", "if !keep_awake { p.let_sleep() }", ""),
    ("plays on after the route is gone", "    if !p.open { return }\n    p.wants = false\n    p.calm(false)\n    p.played_before = false", "    if !p.open { return }\n    p.calm(false)\n    p.played_before = false"),
    ("resumes hours later", "Phone.wall() - t <= RESUME_GRACE", "true"),
    ("a seek ends a chapter", "at - b > CHAPTER_STEP", "at - b > 1000.0"),
    ("keeps the old item's place when the queue goes on", "p.activate(i)\n    p.hold_before_broken()", "p.at = i\n    p.hold_before_broken()"),
    ("never watches for stalls", "if p.stall is .Some(_) { return }", "return"),
    ("loses the goal while loading anew", "    p.goal = at\n    p.last = at\n    p.settled = false\n    p.load_rest(p.at, at, retried, recovering, false)", "    p.settled = false\n    p.load_rest(p.at, seconds(Deck.time()), retried, recovering, false)"),
    ("does not note before a clip", "if clip && !p.clip { let _ = p.note(true, .None, .None) }", ""),
]
