package com.teamofsilicons.extend.core

/**
 * How closely the app watches its own setup. What a Carbon switches in Android's settings tells the
 * app by itself; the rest is looked at often only while somebody waits for it.
 */
object SetupWatch {
    const val CLOSE_MS = 3_000L
    /** On an idle device, for whatever changed without a word. */
    const val IDLE_MS = 15 * 60_000L

    /** During a session, and while the setup isn't finished and the device is awake. */
    fun closely(s: UiState): Boolean =
        s.session != null || s.awake?.awake != false && s.report?.setup?.state != "complete"
}
