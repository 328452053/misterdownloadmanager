package com.misterdownloadmanager.android

import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicLong

/**
 * A tab's shield figures: those of the page shown, and those of the page on its way.
 *
 * A page's own requests reach the request threads before its onPageStarted reaches the main
 * thread (on a fast site, all of its first ones), so figures started from zero there lost them,
 * or kept the last requests of the page before (#2481). A navigation's figures start at its
 * main-frame request instead, which comes before its page's own; the page that then starts at
 * that address takes them. A page started any other way (from the history's cache, or after a
 * redirect elsewhere) starts from zero, as before.
 */
class ShieldFigures {
    class Counts {
        val requests = AtomicInteger()
        val blocked = AtomicInteger()
        val blockNanos = AtomicLong()
        val blockMax = AtomicLong()
        val checks = AtomicInteger()
    }

    private class Coming(val address: String) {
        val counts = Counts()
    }

    /** The figures of the page shown. */
    @Volatile
    var shown = Counts()
        private set

    @Volatile
    private var coming: Coming? = null

    /** A request thread: the main frame asks for `address`, a page on its way. */
    fun navigating(address: String) {
        coming = Coming(page(address))
    }

    /**
     * A request thread: one of the page's own requests, counted for the page shown and for the
     * one on its way (a download asked for by the main frame never becomes a page: the page
     * shown goes on counting).
     */
    fun count(each: (Counts) -> Unit) {
        val s = shown
        each(s)
        coming?.counts?.let { if (it !== s) each(it) }
    }

    /** The main thread: a page started at `address`, with what its requests already have. */
    fun pageStarted(address: String) {
        val c = coming
        shown = if (c != null && c.address == page(address)) c.counts else Counts()
        coming = null
    }

    /** The page moved to another of its own addresses (`history.pushState`): from zero. */
    fun addressChanged() {
        shown = Counts()
    }

    // A request never carries the address's `#…` part; the page's address may.
    private fun page(address: String) = address.substringBefore('#')
}
