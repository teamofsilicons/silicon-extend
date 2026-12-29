package com.teamofsilicons.extend.driver

/**
 * `--settle`: after an action, wait until the screen stops changing and answer with what is on it,
 * so a Silicon needs no second command to look.
 */
data class Settle(val quietMs: Long, val timeoutMs: Long) {
    data class Waited(val settled: Boolean, val ms: Long)

    /**
     * Waits until the screen has read the same for [quietMs], at most [atMostMs]. [changes] counts
     * what Android reports as changed; only then is the screen read again ([look]), since a
     * spinner reports changes for ever without changing a word.
     */
    suspend fun awaitQuiet(
        atMostMs: Long,
        now: () -> Long,
        changes: () -> Long,
        look: () -> String,
        pause: suspend (Long) -> Unit,
    ): Waited {
        val start = now()
        var seen = changes()
        var screen = look()
        var since = now()
        while (true) {
            val time = now()
            if (time - since >= quietMs) return Waited(true, time - start)
            if (time - start >= atMostMs) return Waited(false, time - start)
            pause(POLL_MS)
            val count = changes()
            if (count == seen) continue
            seen = count
            val next = look()
            if (next != screen) {
                screen = next
                since = now()
            }
        }
    }

    companion object {
        private const val POLL_MS = 50L

        /** What [args] ask for after [cmd]. Commands that only look have nothing to wait for. */
        fun wanted(cmd: Cmd, args: List<String>): Settle? {
            if ("--settle" !in args || !acts(cmd)) return null
            fun ms(flag: String, default: Long): Long {
                val at = args.indexOf(flag)
                val text = if (at >= 0) args.getOrNull(at + 1) else args.firstOrNull { it.startsWith("$flag=") }?.substringAfter('=') ?: return default
                return text?.toLongOrNull()?.takeIf { it >= 0 } ?: throw CommandFailure.invalid("$flag takes milliseconds, got \"${text.orEmpty()}\"")
            }
            // The device engine's own defaults.
            return Settle(ms("--settle-quiet", 500), ms("--timeout", 10_000))
        }

        private fun acts(cmd: Cmd): Boolean = when (cmd) {
            is Cmd.Click, is Cmd.LongPress, is Cmd.Fill, is Cmd.Type, is Cmd.Focus, is Cmd.Scroll, is Cmd.Swipe,
            is Cmd.Gesture, Cmd.Back, Cmd.Home, Cmd.AppSwitcher, is Cmd.TvRemote, is Cmd.Open, is Cmd.Close -> true
            is Cmd.Find -> cmd.action in setOf("click", "focus", "fill", "type")
            is Cmd.Alert -> cmd.action == "accept" || cmd.action == "dismiss"
            else -> false
        }
    }
}
