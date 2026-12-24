package com.misterdownloadmanager.android

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** When the downloads' service may be stopped: never while Android still has a start of it to bring. */
class ServiceStartsTest {
    @Test
    fun `a start on its way keeps the service until it came`() {
        val s = ServiceStarts()
        assertFalse("none asked", s.onTheWay)
        s.asked()
        assertTrue("a download over at once must not stop it now", s.onTheWay)
        s.arrived()
        assertFalse(s.onTheWay)
    }

    @Test
    fun `every start asked is waited for`() {
        val s = ServiceStarts()
        s.asked()
        s.asked()
        s.arrived()
        assertTrue("the second is still on its way", s.onTheWay)
        s.arrived()
        assertFalse(s.onTheWay)
    }

    @Test
    fun `a refused start and one nobody asked for leave nothing behind`() {
        val s = ServiceStarts()
        s.asked()
        s.refused()
        assertFalse(s.onTheWay)
        s.arrived()
        s.asked()
        assertTrue("the next one counts in full", s.onTheWay)
    }
}
