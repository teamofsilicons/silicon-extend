package com.teamofsilicons.extend

import com.teamofsilicons.extend.driver.CommandFailure
import com.teamofsilicons.extend.driver.CommandParser
import com.teamofsilicons.extend.driver.Settle
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Test

class SettleTest {
    private fun wanted(command: String, vararg args: String) =
        Settle.wanted(CommandParser.parse(command, args.toList()), args.toList())

    @Test
    fun settleBelongsToCommandsThatAct() {
        val default = Settle(500, 10_000)
        assertEquals(default, wanted("click", "@e3", "--settle"))
        assertEquals(default, wanted("fill", "@e3", "hello", "--settle"))
        assertEquals(default, wanted("back", "--settle"))
        assertEquals(default, wanted("tv-remote", "press", "down", "--settle"))
        assertEquals(default, wanted("find", "Save", "click", "--settle"))
        assertNull(wanted("click", "@e3"))
        assertNull(wanted("snapshot", "-i", "--settle"))
        assertNull(wanted("find", "Save", "list", "--settle"))
        assertEquals(Settle(200, 3_000), wanted("click", "@e3", "--settle", "--settle-quiet", "200", "--timeout=3000"))
        assertThrows(CommandFailure::class.java) { wanted("click", "@e3", "--settle", "--settle-quiet", "soon") }
    }

    /** A screen that reads what [reads] says at each moment, reporting a change every 50 ms while [busy]. */
    private fun wait(atMostMs: Long, busy: (Long) -> Boolean, reads: (Long) -> String): Pair<Settle.Waited, Int> {
        var time = 0L
        var changes = 0L
        var looks = 0
        val waited = runBlocking {
            Settle(500, atMostMs).awaitQuiet(
                atMostMs,
                now = { time },
                changes = { changes },
                look = { looks++; reads(time) },
                pause = { time += it; if (busy(time)) changes++ },
            )
        }
        return waited to looks
    }

    @Test
    fun aScreenThatDoesNotChangeIsReadOnce() {
        assertEquals(Settle.Waited(true, 500) to 1, wait(10_000, { false }, { "Home" }))
    }

    @Test
    fun itWaitsForTheLastChange() {
        val (waited, _) = wait(10_000, { it <= 300 }, { if (it < 300) "Loading $it" else "Done" })
        assertEquals(Settle.Waited(true, 800), waited)
    }

    @Test
    fun aSpinnerThatChangesNoWordIsQuiet() {
        assertEquals(Settle.Waited(true, 500), wait(10_000, { true }, { "Loading" }).first)
    }

    @Test
    fun aTickerEndsTheWaitAtItsLimit() {
        assertEquals(Settle.Waited(false, 2_000), wait(2_000, { true }, { "$it" }).first)
    }
}
