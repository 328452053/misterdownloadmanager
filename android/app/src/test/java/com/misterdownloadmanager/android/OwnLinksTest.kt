package com.misterdownloadmanager.android

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** A page's "open in app" link that MDM itself would take opens in the tab, never in MDM's own download window. */
class OwnLinksTest {
    private val own = "com.misterdownloadmanager.debug"
    private val view = "android.intent.action.VIEW"

    @Test
    fun `a file's link MDM's download entry would take opens in the tab`() {
        // intent://host/file.zip#Intent;scheme=https;type=application/zip;end
        assertTrue(OwnLinks.inTab(view, "https", listOf(own), own))
        assertTrue(OwnLinks.inTab(view, "HTTP", listOf("org.example.dm", own), own))
        assertTrue(OwnLinks.inTab(null, "http", listOf(own), own))
    }

    @Test
    fun `a web address other browsers and MDM would take opens in the tab`() {
        assertTrue(OwnLinks.inTab(view, "https", listOf("com.android.chrome", "org.mozilla.firefox", own), own))
    }

    @Test
    fun `a link only other apps take goes to them`() {
        // A package named in the link (package=...): only that app resolves it.
        assertFalse(OwnLinks.inTab(view, "https", listOf("com.example.app"), own))
        assertFalse(OwnLinks.inTab(view, "https", emptyList(), own))
    }

    @Test
    fun `other schemes and actions keep their way`() {
        // A magnet link is MDM's own as before; mail, a market link: other apps.
        assertFalse(OwnLinks.inTab(view, "magnet", listOf(own), own))
        assertFalse(OwnLinks.inTab(view, "mailto", listOf("com.example.mail"), own))
        assertFalse(OwnLinks.inTab("android.intent.action.SEND", "https", listOf(own), own))
        assertFalse(OwnLinks.inTab(view, null, listOf(own), own))
    }
}
