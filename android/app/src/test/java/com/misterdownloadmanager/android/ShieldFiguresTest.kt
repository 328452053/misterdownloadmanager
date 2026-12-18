package com.misterdownloadmanager.android

import org.junit.Assert.assertEquals
import org.junit.Test

/** The shield counts each page's own requests, whichever thread hears of the page first. */
class ShieldFiguresTest {
    private fun ShieldFigures.request(blocked: Boolean = false) {
        count { it.requests.incrementAndGet() }
        if (blocked) count { it.blocked.incrementAndGet() }
    }

    @Test
    fun `a page's requests before its start reaches the main thread are its own`() {
        val f = ShieldFigures()
        f.pageStarted("https://one.example/")
        repeat(5) { f.request(blocked = true) }
        f.navigating("https://two.example/b")
        repeat(3) { f.request(blocked = true) } // two's own, before its onPageStarted
        f.pageStarted("https://two.example/b")
        assertEquals(3, f.shown.requests.get())
        assertEquals(3, f.shown.blocked.get())
        f.request()
        assertEquals(4, f.shown.requests.get())
    }

    @Test
    fun `the page shown keeps counting while the next one is on its way`() {
        val f = ShieldFigures()
        f.pageStarted("https://one.example/")
        f.request(blocked = true)
        f.navigating("https://files.example/a.zip") // a download: never a page
        f.request(blocked = true)
        assertEquals(2, f.shown.blocked.get())
    }

    @Test
    fun `a page started elsewhere than asked, or from the history, starts from zero`() {
        val f = ShieldFigures()
        f.pageStarted("https://one.example/")
        f.navigating("https://two.example/")
        f.request(blocked = true)
        f.pageStarted("https://three.example/") // a redirect
        assertEquals(0, f.shown.requests.get())
        f.request()
        f.pageStarted("https://one.example/") // back, from the cache: no main-frame request
        assertEquals(0, f.shown.requests.get())
    }

    @Test
    fun `the address's own part after # doesn't make another page`() {
        val f = ShieldFigures()
        f.navigating("https://two.example/doc")
        f.request()
        f.pageStarted("https://two.example/doc#part")
        assertEquals(1, f.shown.requests.get())
    }

    @Test
    fun `an app-like site's next address counts from zero`() {
        val f = ShieldFigures()
        f.pageStarted("https://app.example/")
        repeat(4) { f.request(blocked = true) }
        f.addressChanged()
        assertEquals(0, f.shown.blocked.get())
        f.request(blocked = true)
        assertEquals(1, f.shown.blocked.get())
    }
}
