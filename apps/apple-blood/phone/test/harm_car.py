PACKAGE, FILE = "phone/unkind", "phone/car/car.blood"
HARMS = [
    ("hands over a seek that has not arrived", "if p.clip || p.on_the_way { return }", "if p.clip { return }"),
    ("keeps places of clips", "if p.clip || p.on_the_way { return }", "if p.on_the_way { return }"),
    ("lets go of the car before the end is kept", "        let _ = p.stop(true)\n        c.record(p, true, false)\n        c.owner = .None\n        c.listed = .None", "        let _ = p.stop(true)\n        c.owner = .None\n        c.record(p, true, false)\n        c.listed = .None"),
    ("claims a jump for ever", "if clear is .Some(_) { c.not_back() }", ""),
    ("takes the end of the queue for the end of the book", "if !clip && c.stops_before is .Some(s) {", "if false && c.stops_before is .Some(s) {"),
    ("forgets the last place when the page takes over", "if c.owner is .Some(_) { c.record(p, true, false); c.owner = .None }", "c.owner = .None"),
    ("trusts the clock for the order", "n.updated_at = later_than(before, s.updated_at)", "n.updated_at = s.updated_at"),
    ("a sign-out can be undone by a file that stayed", "if Settings.flag(INVALIDATED) { return Library.empty() }", ""),
    ("does not keep where the last book was", "    // The book before this one, up to now.\n    c.record(p, true, false)", ""),
]
