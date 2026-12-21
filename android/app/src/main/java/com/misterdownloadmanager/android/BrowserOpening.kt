package com.misterdownloadmanager.android

/**
 * Which page the browser's screen shows as it opens ([BrowserActivity.onCreate]).
 *
 * A page costs the phone's main thread: the first one in the app's process starts WebView itself
 * there (its library and its browser engine), then each frame waits on the page's drawing. Opened
 * for its settings page alone (Settings → Browser's search engine, home page or clear data), the
 * screen used to load the home page under them all the same, so Browser settings froze wherever
 * the browser did (#3532), with the ad blocker on or off. It shows no page under them now; the
 * browser shows one once the person goes to it.
 */
object BrowserOpening {
    enum class Page {
        /** The address the screen was opened with, in a new tab. */
        ASKED,

        /** The current tab, as it was left. */
        CURRENT,

        /** A new tab with the home page (no tab yet). */
        HOME,

        /** None: the screen opened for a page of its own (its settings), over no page. */
        NONE,
    }

    /**
     * `asked`: the address the screen was opened with; `show`: the page of its own it was
     * opened for (`settings`, `clear`); `tab`: a tab exists; `tabShown`: that tab's page is already
     * made (WebView started in this process, nothing to load), so showing it costs nothing.
     */
    fun page(asked: String?, show: String?, tab: Boolean, tabShown: Boolean): Page = when {
        asked != null -> Page.ASKED
        show != null && !tabShown -> Page.NONE
        tab -> Page.CURRENT
        else -> Page.HOME
    }
}
