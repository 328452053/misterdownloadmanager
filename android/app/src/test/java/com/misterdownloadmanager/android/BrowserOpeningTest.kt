package com.misterdownloadmanager.android

import com.misterdownloadmanager.android.BrowserOpening.Page
import org.junit.Assert.assertEquals
import org.junit.Test

/** Browser settings opened alone load no page under them (#3532); the browser itself does. */
class BrowserOpeningTest {
    @Test
    fun `settings opened alone load no page under them`() {
        for (show in listOf("settings", "clear")) {
            assertEquals(show, Page.NONE, BrowserOpening.page(null, show, tab = false, tabShown = false))
            // Saved tabs from an earlier run: none is loaded for the settings either.
            assertEquals(show, Page.NONE, BrowserOpening.page(null, show, tab = true, tabShown = false))
        }
    }

    @Test
    fun `settings over a page already shown keep it`() {
        assertEquals(Page.CURRENT, BrowserOpening.page(null, "settings", tab = true, tabShown = true))
    }

    @Test
    fun `the browser itself shows a page`() {
        assertEquals(Page.HOME, BrowserOpening.page(null, null, tab = false, tabShown = false))
        assertEquals(Page.CURRENT, BrowserOpening.page(null, null, tab = true, tabShown = false))
        assertEquals(Page.ASKED, BrowserOpening.page("https://example.com/", null, tab = true, tabShown = true))
        // An address given with the settings asked too: the address wins (a link shared meanwhile).
        assertEquals(Page.ASKED, BrowserOpening.page("https://example.com/", "settings", tab = false, tabShown = false))
    }
}
