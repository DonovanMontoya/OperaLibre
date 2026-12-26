PACKAGE, FILE = "phone/loads", "phone/loads/loads.blood"
HARMS = [
    ("puts files of an ended attempt in place", "if j.attempt_id != i.attempt_id || !j.waits() || !knows(j, i) { return false }\n    if i.is_libro() {", "if i.is_libro() {"),
    ("keeps the token of a finished file", "if y.destination == i.destination { y.source = .None }", "if y.destination == \"\" { y.source = .None }"),
    ("counts a file twice", "|| j.handled_task_ids.contains(id)", ""),
    ("does not start what was cut again", "        if j.state == \"running\" && left == 0 { if j.items().len() > 0 { j.state = \"queued\"; j.errors = [] } else { j.state = \"failed\"; j.errors = [RETRY.clone()] } }\n        jobs.all[k].1 = j", "        jobs.all[k].1 = j"),
    ("starts two books at once", "if busy.len() > 0 {", "if busy.len() > 99 {"),
    ("believes the list more than the disk", "if j.state == \"completed\" && needed < j.required_total {", "if false {"),
    ("follows any redirect", "w.allows(s) && w.allows(to)", "w.allows(s)"),
    ("takes another length for the whole", "|| length >= 0 && size != length", ""),
    ("throws away what a cut left", "if !by_us && rest is .Some(r)", "if by_us && rest is .Some(r)"),
    ("cancelling leaves the files", "for i in items { l.forget_rest(i); if l.place(i.destination) is .Some(p) { downloads.drop_file(p) } }\n    l.recover()\n    Carrier.answer(call, .Ok(\"\"))", "l.recover()\n    Carrier.answer(call, .Ok(\"\"))"),
    ("lets old transfers run on", "if !j.waits() || !still_wanted(j, t) { stop.push(t.id) }", "if j.state == \"completed\" { stop.push(t.id) }"),
]
