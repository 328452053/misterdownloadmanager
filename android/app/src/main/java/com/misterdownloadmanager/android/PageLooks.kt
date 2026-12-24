package com.misterdownloadmanager.android

import android.graphics.Bitmap
import android.graphics.Rect
import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import android.util.Log
import android.view.PixelCopy
import android.view.Window
import android.webkit.WebView
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit

/** The page's area in the window, and what of MDM's own lies over it. */
class PagePlace(val page: Rect, val over: List<Rect>)

/**
 * [PageLook]'s questions, asked of the phone. Three threads, so none waits for another: its clock;
 * the one that asks for the picture (before Android 14, `PixelCopy.request` holds its caller until
 * the drawing thread has made the copy: hwui's RenderProxy::copySurfaceInto); and the one the
 * picture comes back on. The main thread is only ever posted to.
 *
 * A picture is [W] by [H] points, scaled down by the copy itself: 8 KB, in memory only, gone
 * once it is looked at. A private tab's is no different: nothing of it is kept, written or logged.
 */
object PageLooks {
    private const val W = 32
    private const val H = 64
    private val main = Handler(Looper.getMainLooper())

    private val clock by lazy {
        Executors.newSingleThreadScheduledExecutor { r -> Thread(r, "mdm-page-look").apply { isDaemon = true } }
    }
    private val asker by lazy {
        Executors.newSingleThreadExecutor { r -> Thread(r, "mdm-page-copy").apply { isDaemon = true } }
    }
    private val answers by lazy { Handler(HandlerThread("mdm-page-seen").apply { start() }.looper) }

    /** A look at `web`'s page in `window` from its start on; `place` is asked on the main thread; `givenBack` as [PageLook]'s. */
    fun watch(window: Window, web: WebView, givenBack: Boolean, place: () -> PagePlace?, decided: (PageLook.Verdict) -> Unit): PageLook<PagePlace> {
        val side = object : PageLook.Side<PagePlace> {
            override fun place(answer: (PagePlace?) -> Unit) {
                main.post { answer(place()) }
            }

            override fun picture(place: PagePlace?, answer: (PagePicture?) -> Unit) {
                asker.execute { copy(window, place, answer) }
            }

            override fun ask(answer: (String?) -> Unit) {
                main.post {
                    try {
                        web.evaluateJavascript(LitPoints.ASK) { if (!DrawFault.pageSilent()) answer(it) }
                    } catch (e: Exception) {
                        // The page was let go meanwhile: no answer.
                        Log.w(Browser.TAG, "page look: the page can't be asked", e)
                    }
                }
            }
        }
        val after = { ms: Long, what: () -> Unit ->
            clock.schedule({
                try {
                    what()
                } catch (e: Exception) {
                    Log.w(Browser.TAG, "page look", e)
                }
            }, ms, TimeUnit.MILLISECONDS)
            Unit
        }
        return PageLook(side, givenBack, after, decided).also { it.start() }
    }

    private fun copy(window: Window, place: PagePlace?, answer: (PagePicture?) -> Unit) {
        val began = System.nanoTime()
        try {
            val small = Bitmap.createBitmap(W, H, Bitmap.Config.ARGB_8888)
            // A little inside the page: the copy's scaling mixes neighbours, and the bars aren't its own.
            val from = place?.page?.let { Rect(it).apply { inset(2, 2) } }
            PixelCopy.request(window, from, small, { result ->
                if (DrawFault.pictureSilent()) return@request
                val picture = if (result == PixelCopy.SUCCESS) read(small, place) else null
                small.recycle()
                // The measure of a look's cost, and nothing of what it showed but how much was never drawn.
                Log.i(Browser.TAG, "page look: ${picture?.undrawn() ?: "no picture ($result)"} black, ${(System.nanoTime() - began) / 1000} µs")
                answer(picture)
            }, answers)
        } catch (e: Exception) {
            // No window to copy from yet, or any more.
            Log.i(Browser.TAG, "page look: no picture (${e.javaClass.simpleName})")
            answer(null)
        }
    }

    private fun read(small: Bitmap, place: PagePlace?): PagePicture {
        val px = IntArray(W * H)
        small.getPixels(px, 0, W, 0, 0, W, H)
        val page = place?.page
        if (page == null || place.over.isEmpty()) return PagePicture(px, W, H)
        val covered = BooleanArray(W * H) { i ->
            val x = page.left + (i % W + 0.5f) * page.width() / W
            val y = page.top + (i / W + 0.5f) * page.height() / H
            place.over.any { it.contains(x.toInt(), y.toInt()) }
        }
        return PagePicture(px, W, H, covered)
    }
}
