package app.assistant

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** What leaves the phone from its calendars, and when it is sent again. */
class CalendarPayloadTest {
    private fun row(id: Long, begin: Long, title: String? = "Swim", end: Long = begin + 3600_000, allDay: Boolean = false, location: String? = null, cal: String? = "Family") =
        CalendarPayload.Row(id, begin, end, allDay, title, location, cal)

    @Test
    fun uidIsEventIdAndBeginSoRepeatsStayApart() {
        val e = CalendarPayload.events(listOf(row(7, 1000), row(7, 90_000)))
        assertEquals(listOf("7:1000", "7:90000"), e.map { it.uid })
    }

    @Test
    fun soonestFirstAndRepeatsOfOneRowDropped() {
        val e = CalendarPayload.events(listOf(row(3, 5000), row(1, 1000), row(2, 3000), row(1, 1000)))
        assertEquals(listOf("1:1000", "2:3000", "3:5000"), e.map { it.uid })
    }

    @Test
    fun atMost600AreSentAndTheyAreTheSoonest() {
        val rows = (1..800).map { row(it.toLong(), (801 - it) * 60_000L) }
        val e = CalendarPayload.events(rows)
        assertEquals(CalendarPayload.MAX_EVENTS, e.size)
        assertEquals(60_000L, e.first().begin)
        assertEquals(600 * 60_000L, e.last().begin)
    }

    @Test
    fun textIsTrimmedAndCut() {
        val e = CalendarPayload.events(listOf(row(1, 0, title = "  " + "t".repeat(300), location = "l".repeat(250), cal = "c".repeat(90)))).single()
        assertEquals(200, e.title.length)
        assertEquals(200, e.location.length)
        assertEquals(60, e.calendar.length)
        val none = CalendarPayload.events(listOf(row(2, 0, title = null, location = null, cal = null))).single()
        assertEquals("", none.title)
        assertEquals("", none.location)
        assertEquals("", none.calendar)
    }

    @Test
    fun aCutNeverSplitsAnEmoji() {
        val s = "a".repeat(199) + "\uD83C\uDFCA" // 199 letters and a swimmer: the swimmer would be split at 200
        assertEquals("a".repeat(199), CalendarPayload.cut(s, 200))
        assertEquals("ab", CalendarPayload.cut("ab", 200))
    }

    @Test
    fun anEndBeforeTheBeginIsMadeTheBeginAndBadIdsAreDropped() {
        val e = CalendarPayload.events(listOf(row(1, 5000, end = 1000), row(0, 10), row(-1, 20)))
        assertEquals(1, e.size)
        assertEquals(5000L, e.single().end)
    }

    @Test
    fun theBodyHasOnlyTheAgreedFieldsAndIsEscaped() {
        val e = CalendarPayload.events(listOf(row(4, 100, title = "Say \"hi\"\n\\ now", allDay = true, location = "Pool", cal = "School")))
        val body = CalendarPayload.json(1, 2, "Europe/Amsterdam", e)
        assertEquals(
            "{\"from\":1,\"to\":2,\"tz\":\"Europe/Amsterdam\",\"events\":[{\"uid\":\"4:100\",\"title\":\"Say \\\"hi\\\"\\n\\\\ now\",\"begin\":100,\"end\":3600100," +
                "\"all_day\":true,\"location\":\"Pool\",\"calendar\":\"School\"}]}",
            body,
        )
        assertEquals("{\"from\":1,\"to\":2,\"tz\":\"UTC\",\"events\":[]}", CalendarPayload.json(1, 2, "UTC", emptyList()))
    }

    @Test
    fun controlCharactersAndLineSeparatorsAreEscaped() {
        assertEquals("\"a\\u0001b\\u2028c\\td\"", CalendarPayload.quote("a\u0001b\u2028c\td"))
    }

    @Test
    fun theHashFollowsEventsAndZoneButNotTheWindow() {
        val a = CalendarPayload.events(listOf(row(1, 1000)))
        val b = CalendarPayload.events(listOf(row(1, 1000, title = "Swim lesson")))
        assertEquals(CalendarPayload.hash("UTC", a), CalendarPayload.hash("UTC", a))
        assertNotEquals(CalendarPayload.hash("UTC", a), CalendarPayload.hash("UTC", b))
        assertNotEquals(CalendarPayload.hash("UTC", a), CalendarPayload.hash("Europe/Amsterdam", a))
        assertEquals(64, CalendarPayload.hash("UTC", a).length)
    }

    @Test
    fun sendOnlyWhenChangedOrSixHoursPassed() {
        val h = "h1"
        val now = 100L * 3600_000
        assertTrue(CalendarPayload.due(now, h, null, 0, 0, false)) // never sent
        assertFalse(CalendarPayload.due(now, h, h, now - 3600_000, 0, false)) // same, an hour ago
        assertTrue(CalendarPayload.due(now, "h2", h, now - 60_000, 0, false)) // changed
        assertTrue(CalendarPayload.due(now, h, h, now - 6 * 3600_000, 0, false)) // six hours
        assertTrue(CalendarPayload.due(now, h, h, now + 60_000, 0, false)) // the clock went back
    }

    @Test
    fun aFailureWaitsUnlessTurnedOnNow() {
        val now = 100L * 3600_000
        assertFalse(CalendarPayload.due(now, "h2", "h1", 0, now - 60_000, false))
        assertTrue(CalendarPayload.due(now, "h2", "h1", 0, now - CalendarPayload.RETRY_MS, false))
        assertTrue(CalendarPayload.due(now, "h1", "h1", now, now - 60_000, true))
    }
}
