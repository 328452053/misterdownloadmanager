package com.misterdownloadmanager.android

import com.misterdownloadmanager.android.PageLook.Verdict
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.Random

/**
 * A page the phone loads and never draws is found, and only that (#2736): never a page that is
 * black by itself, a dark one, a slow one or a video, and never by waiting for a thread that hangs.
 */
class BlackPageTest {
    private companion object {
        const val W = 32
        const val H = 64
        const val BLACK = 0xFF000000.toInt()
        const val WHITE = 0xFFFFFFFF.toInt()
        const val DARK = 0xFF121212.toInt()

        fun picture(covered: BooleanArray? = null, at: (Int, Int) -> Int) =
            PagePicture(IntArray(W * H) { at(it % W, it / W) }, W, H, covered)

        val black = picture { _, _ -> BLACK }
        val drawn = picture { x, y -> if ((x + y) % 7 == 0) BLACK else WHITE }

        /** The page says it is light everywhere, as WebView hands that over. */
        const val LIT = "\"10,6 50,6 90,6 10,50 50,50 90,94\""
    }

    /** A phone, its time run by hand: what it shows and says at each moment (null: no answer, ever). */
    private class Phone(givenBack: Boolean = false) {
        var now = 0L
        private val due = java.util.PriorityQueue<Triple<Long, Int, () -> Unit>>(compareBy({ it.first }, { it.second }))
        private var n = 0
        val verdicts = ArrayList<Pair<Verdict, Long>>()
        var pictures = 0
        var asked = 0
        var software = false

        var place: () -> (() -> String?)? = { { "here" } }
        var picture: () -> (() -> PagePicture?)? = { { drawn } }
        var says: () -> (() -> String?)? = { { LIT } }

        val held = ArrayList<(PagePicture?) -> Unit>()

        fun after(ms: Long, what: () -> Unit) {
            due += Triple(now + ms, n++, what)
        }

        val look = PageLook(
            object : PageLook.Side<String> {
                override fun place(answer: (String?) -> Unit) {
                    this@Phone.place()?.let { answer(it()) }
                }
                override fun picture(place: String?, answer: (PagePicture?) -> Unit) {
                    pictures++
                    val p = this@Phone.picture()
                    if (p == null) held += answer else answer(p())
                }
                override fun ask(answer: (String?) -> Unit) {
                    asked++
                    says()?.let { answer(it()) }
                }
            },
            givenBack,
            ::after,
        ) { v ->
            verdicts += v to now
            if (v == Verdict.TRY || v == Verdict.KEEP || v == Verdict.HUNG) software = true
            if (v == Verdict.BACK || v == Verdict.AGAIN || v == Verdict.NOT_HUNG) software = false
        }

        fun run(until: Long): Phone {
            while (due.isNotEmpty() && due.peek()!!.first <= until) {
                val (at, _, what) = due.poll()!!
                now = at
                what()
            }
            now = until
            return this
        }

        /** The page started and shown at once, two minutes gone by. */
        fun shown(): Phone {
            look.start()
            look.shown()
            return run(120_000)
        }

        fun names() = verdicts.map { it.first }

        /** What lay over the page is gone (BrowserActivity). */
        fun uncovered() = look.uncovered()
    }

    // ---- the picture ----

    @Test
    fun `an undrawn page is black from side to side`() {
        assertEquals(1f, black.undrawn())
        assertEquals("see-through black is black on the screen", 1f, picture { _, _ -> 0 }.undrawn())
        assertEquals(0f, drawn.undrawn())
        assertEquals("the darkest grey is a drawn page", 0f, picture { _, _ -> 0xFF010101.toInt() }.undrawn())
        assertEquals("one word is enough", 0f, picture { x, y -> if (x == 9 && y == 20) 0xFF303030.toInt() else BLACK }.undrawn())
    }

    @Test
    fun `black with one plain strip under it is undrawn, as the third picture of 3694 shows`() {
        // 1531 of the page's 1966 pixels black, the rest white.
        val edge = (H * 1531 / 1966)
        val strip = picture { _, y -> if (y < edge) BLACK else if (y == edge) 0xFF7F7F7F.toInt() else WHITE }
        assertEquals(edge / H.toFloat(), strip.undrawn())
        assertEquals("a strip with something in it is a page", 0f, picture { x, y -> if (y < edge) BLACK else if (x == 3) DARK else WHITE }.undrawn())
        assertEquals("a black header is not", 0f, picture { _, y -> if (y < H / 4) BLACK else WHITE }.undrawn())
    }

    @Test
    fun `what MDM lays over the page is not the page`() {
        val chip = BooleanArray(W * H) { it / W > 55 && it % W > 20 }
        val at = { x: Int, y: Int -> if (y > 55 && x > 20) 0xFF00AA00.toInt() else BLACK }
        assertEquals(0f, picture(null, at).undrawn())
        assertEquals(1f, picture(chip, at).undrawn())
    }

    @Test
    fun `any picture with a point that is not black in its upper part is drawn`() {
        // The rule for every input: the look can't call a page undrawn over a point that was drawn there.
        val r = Random(2736)
        repeat(2000) {
            val at = r.nextInt((H * 0.4).toInt()) * W + r.nextInt(W)
            val color = 1 + r.nextInt(0xFFFFFF)
            assertEquals("point $at, colour ${color.toString(16)}", 0f, picture { x, y -> if (y * W + x == at) color else BLACK }.undrawn())
        }
    }

    @Test
    fun `the page's answer counts inside the black part alone`() {
        assertTrue(LitPoints.inside(LIT, 1f))
        assertFalse("two points", LitPoints.inside("\"10,6 50,6\"", 1f))
        assertFalse("all in the strip below", LitPoints.inside("\"10,83 30,83 50,94 70,94\"", 0.78f))
        for (nothing in listOf(null, "null", "\"\"", "", "\"x\"", "\"a,b c,d e,f\"")) assertFalse("$nothing", LitPoints.inside(nothing, 1f))
    }

    // ---- the decision ----

    @Test
    fun `a page that stays black is drawn without the chip, and that is kept once the chip fails it again`() {
        val p = Phone()
        p.picture = { { if (p.software) drawn else black } }
        p.shown()
        assertEquals(listOf(Verdict.TRY to 5_000L, Verdict.AGAIN to 6_500L, Verdict.KEEP to 9_000L), p.verdicts)
        assertTrue(p.software)
    }

    @Test
    fun `the chip gets a page back once, never twice`() {
        val p = Phone(givenBack = true)
        p.picture = { { if (p.software) drawn else black } }
        p.shown()
        assertEquals(listOf(Verdict.TRY to 5_000L, Verdict.KEEP to 6_500L), p.verdicts)
    }

    @Test
    fun `given back, a page that turned black by itself keeps nothing`() {
        val p = Phone()
        p.picture = { { if (p.software) drawn else black } }
        p.says = { { if (p.now > 6_500) "\"\"" else LIT } }
        p.shown()
        assertEquals(listOf(Verdict.TRY, Verdict.AGAIN, Verdict.CHIP), p.names())
        assertFalse(p.software)
    }

    @Test
    fun `a first frame that is only late keeps nothing`() {
        // Black on the chip past the third look, then drawn: the try shows the page, but so does the chip.
        for (at in listOf(5_100L, 6_000L, 7_000L)) {
            val p = Phone()
            p.picture = { { if (p.software || p.now >= at) drawn else black } }
            p.shown()
            assertFalse("drawn at $at ms: ${p.verdicts}", Verdict.KEEP in p.names())
            assertFalse("drawn at $at ms: ends with the chip", p.software)
        }
    }

    @Test
    fun `however long something lay over the page, it is looked at once it is gone`() {
        val p = Phone()
        p.picture = { { if (p.software) drawn else black } }
        p.place = { { if (p.now in 2_000L..200_000L) null else "here" } }
        p.shown()
        assertEquals(emptyList<Verdict>(), p.names())
        p.run(200_001)
        p.uncovered()
        p.run(260_000)
        assertEquals("${p.verdicts}", Verdict.KEEP, p.names().lastOrNull())
    }

    @Test
    fun `a page still black without the chip goes back to it`() {
        val p = Phone().apply { picture = { { black } } }.shown()
        assertEquals(listOf(Verdict.TRY, Verdict.BACK), p.names())
        assertFalse(p.software)
    }

    @Test
    fun `a page that is drawn is looked at once and asked nothing`() {
        val p = Phone().shown()
        assertEquals(emptyList<Verdict>(), p.names())
        assertEquals(1, p.pictures)
        assertEquals(0, p.asked)
    }

    @Test
    fun `a dark page is drawn`() {
        assertEquals(emptyList<Verdict>(), Phone().apply { picture = { { picture { _, _ -> DARK } } } }.shown().names())
    }

    @Test
    fun `a page black on purpose, or a video over the screen, never switches`() {
        // Both say no point of theirs is light (LitPoints.ASK: a black background, a video).
        val p = Phone().apply { picture = { { black } }; says = { { "\"\"" } } }.shown()
        assertEquals(emptyList<Verdict>(), p.names())
        assertEquals("few looks", PageLook.LOOKS.size, p.pictures)
    }

    @Test
    fun `a slow page never switches, however late it comes`() {
        for (at in listOf(1_000L, 4_000L, 4_900L)) {
            val p = Phone()
            p.picture = { { if (p.now < at) black else drawn } }
            assertEquals("drawn at $at ms", emptyList<Verdict>(), p.shown().names())
        }
        // Not shown yet: black for as long as the site takes.
        val p = Phone().apply { picture = { { black } } }
        p.look.start()
        p.run(60_000)
        assertEquals(emptyList<Verdict>(), p.names())
        assertEquals(0, p.asked)
        p.picture = { { drawn } }
        p.look.shown()
        assertEquals(emptyList<Verdict>(), p.run(120_000).names())
    }

    @Test
    fun `a page that never answers is tried, and what helped it is not kept for the phone`() {
        val p = Phone().apply { says = { null } }
        p.picture = { { if (p.software) drawn else black } }
        p.shown()
        assertEquals(listOf(Verdict.TRY, Verdict.ONCE), p.names())
        assertTrue("not before the page had its time: ${p.verdicts}", p.verdicts[0].second > 12_000)
    }

    @Test
    fun `no picture to be had decides nothing`() {
        val p = Phone().apply { picture = { { null } } }.shown()
        assertEquals(emptyList<Verdict>(), p.names())
        assertEquals(PageLook.LOOKS.size, p.pictures)
    }

    @Test
    fun `a drawing thread that hangs is found, shown page or not, and the choice made at once`() {
        for (shown in listOf(true, false)) {
            val p = Phone().apply { picture = { null } }
            p.look.start()
            if (shown) p.look.shown()
            p.run(60_000)
            assertEquals("shown: $shown", listOf(Verdict.HUNG), p.names())
            assertEquals("asked once, never waited for again", 1, p.pictures)
            assertTrue("${p.verdicts}", p.verdicts[0].second <= 8_000)
        }
    }

    @Test
    fun `the main thread hanging with it hides nothing`() {
        val p = Phone().apply { place = { null }; picture = { null } }.shown()
        assertEquals(listOf(Verdict.HUNG), p.names())
        // The main thread alone, the drawing thread answering: not the chip.
        val busy = Phone().apply { place = { null }; picture = { { black } }; says = { null } }
        busy.look.start()
        assertEquals(emptyList<Verdict>(), busy.run(60_000).names())
    }

    @Test
    fun `an answer after all takes the choice back`() {
        val p = Phone().apply { picture = { null } }.shown()
        p.look.stop()
        p.held.single()(drawn)
        p.run(130_000)
        assertEquals(listOf(Verdict.HUNG, Verdict.NOT_HUNG), p.names())
        assertFalse(p.software)
    }

    @Test
    fun `something over the page is waited out, and a page left is left`() {
        val p = Phone()
        p.picture = { { if (p.software) drawn else black } }
        p.place = { { if (p.now < 10_000) null else "here" } }
        p.shown()
        assertEquals(listOf(Verdict.TRY, Verdict.AGAIN, Verdict.KEEP), p.names())
        val left = Phone().apply { picture = { { black } } }
        left.look.start()
        left.look.shown()
        left.run(4_000)
        left.look.stop()
        assertEquals(emptyList<Verdict>(), left.run(60_000).names())
    }

    // ---- what is kept ----

    @Test
    fun `the choice is remembered until WebView or Android is updated`() {
        val found = DrawChoice.found("133 a")
        assertTrue(DrawChoice.software(found, "133 a"))
        assertTrue(DrawChoice.isFound(found, "133 a"))
        assertFalse("no look where it is chosen already", DrawChoice.looks(found, "133 a"))
        assertFalse("a new WebView: the chip again", DrawChoice.software(found, "134 a"))
        assertFalse("a new Android: the chip again", DrawChoice.software(found, "133 b"))
        assertTrue("and looked at again", DrawChoice.looks(found, "134 a"))
        assertTrue("before the version is known, as it was", DrawChoice.software(found, null))
    }

    @Test
    fun `a person's choice wins`() {
        val yes = DrawChoice.byHand(true, "133 a")
        assertTrue("yes stays after an update", DrawChoice.software(yes, "134 a"))
        assertFalse("and isn't MDM's doing", DrawChoice.isFound(yes, "133 a"))
        val no = DrawChoice.byHand(false, "133 a")
        assertFalse(DrawChoice.software(no, "133 a"))
        assertFalse("no: MDM doesn't turn it on again", DrawChoice.looks(no, "133 a"))
        assertTrue("until an update", DrawChoice.looks(no, "134 a"))
        assertFalse(DrawChoice.software(null, "133 a"))
        // Settings opened on their own: no WebView has started, so its version isn't known yet.
        val early = DrawChoice.byHand(false, null)
        assertFalse("a No from before the version is known holds too", DrawChoice.looks(early, "133 a"))
        val whole = DrawChoice.completed(early, "133 a")
        assertEquals("and becomes one of that version", no, whole)
        assertTrue("until an update", DrawChoice.looks(whole, "134 a"))
        for (kept in listOf(null, no, yes, DrawChoice.found("133 a"))) assertEquals("$kept", null, DrawChoice.completed(kept, "134 a"))
        assertTrue(DrawChoice.looks(null, "133 a"))
    }
}
