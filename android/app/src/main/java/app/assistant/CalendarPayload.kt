package app.assistant

/**
 * The pure part of [CalendarSync]: which calendar entries are sent, how they are cut, and when to send again.
 * No Android classes (not even org.json), so it runs in a plain JVM unit test (CalendarPayloadTest).
 *
 * Only these fields leave the phone: uid, title, begin, end, all_day, location, calendar name. Never the
 * description, attendees or the account's email.
 */
object CalendarPayload {
    const val MAX_EVENTS = 600
    const val TITLE_MAX = 200
    const val LOCATION_MAX = 200
    const val CALENDAR_MAX = 60
    /** The window read: from a day ago to two weeks ahead. */
    const val BACK_MS = 24L * 3600_000
    const val AHEAD_MS = 14L * 24 * 3600_000
    /** The same calendar is sent again after this long anyway, so the server's copy never goes stale. */
    const val RESEND_MS = 6L * 3600_000
    /** After a failed send, background checks wait this long before the next try. */
    const val RETRY_MS = 15L * 60_000

    /** One instance row as the phone's calendar gives it. Cancelled, declined and hidden ones are left out by the query. */
    data class Row(val eventId: Long, val begin: Long, val end: Long, val allDay: Boolean, val title: String?, val location: String?, val calendar: String?)

    data class Event(val uid: String, val title: String, val begin: Long, val end: Long, val allDay: Boolean, val location: String, val calendar: String)

    /** Rows to events: one per uid ("<EVENT_ID>:<BEGIN>"), soonest first, at most [MAX_EVENTS], text cut. */
    fun events(rows: List<Row>): List<Event> = rows.asSequence()
        .filter { it.eventId > 0 }
        .map { r ->
            Event("${r.eventId}:${r.begin}", cut(r.title, TITLE_MAX), r.begin, maxOf(r.begin, r.end), r.allDay, cut(r.location, LOCATION_MAX), cut(r.calendar, CALENDAR_MAX))
        }
        .distinctBy { it.uid }
        .sortedWith(compareBy<Event>({ it.begin }, { it.end }, { it.uid }))
        .take(MAX_EVENTS)
        .toList()

    /** Trimmed and cut to [max] characters, never in the middle of a surrogate pair (an emoji). */
    fun cut(s: String?, max: Int): String {
        val t = s?.trim().orEmpty()
        if (t.length <= max) return t
        var end = max
        if (end > 0 && Character.isHighSurrogate(t[end - 1])) end--
        return t.substring(0, end).trimEnd()
    }

    /** The body of `POST /v1/calendar/phone`. */
    fun json(from: Long, to: Long, tz: String, events: List<Event>): String =
        "{\"from\":$from,\"to\":$to,\"tz\":${quote(tz)},\"events\":${eventsJson(events)}}"

    fun eventsJson(events: List<Event>): String = events.joinToString(",", "[", "]") { e ->
        "{\"uid\":${quote(e.uid)},\"title\":${quote(e.title)},\"begin\":${e.begin},\"end\":${e.end},\"all_day\":${e.allDay}," +
            "\"location\":${quote(e.location)},\"calendar\":${quote(e.calendar)}}"
    }

    /** What changed is the events and the time zone; `from` and `to` move with the clock, so they are not in it. */
    fun hash(tz: String, events: List<Event>): String {
        val d = java.security.MessageDigest.getInstance("SHA-256").digest((tz + "\n" + eventsJson(events)).toByteArray(Charsets.UTF_8))
        return d.joinToString("") { "%02x".format(it) }
    }

    /**
     * Send now? Always when [force] (the switch was just turned on). Otherwise not within [RETRY_MS] of a failure,
     * and only when the calendar changed or [RESEND_MS] passed since the last good send.
     */
    fun due(now: Long, hash: String, lastHash: String?, lastSentAt: Long, lastFailAt: Long, force: Boolean): Boolean {
        if (force) return true
        if (lastFailAt > 0 && now >= lastFailAt && now - lastFailAt < RETRY_MS) return false
        if (hash != lastHash) return true
        return now < lastSentAt || now - lastSentAt >= RESEND_MS
    }

    /** A JSON string literal. Control characters and the two JavaScript line separators are escaped. */
    fun quote(s: String): String {
        val b = StringBuilder(s.length + 2).append('"')
        for (c in s) {
            when (c) {
                '"' -> b.append("\\\"")
                '\\' -> b.append("\\\\")
                '\n' -> b.append("\\n")
                '\r' -> b.append("\\r")
                '\t' -> b.append("\\t")
                '\u2028', '\u2029' -> b.append("\\u").append(String.format("%04x", c.code))
                else -> if (c < ' ') b.append("\\u").append(String.format("%04x", c.code)) else b.append(c)
            }
        }
        return b.append('"').toString()
    }
}
