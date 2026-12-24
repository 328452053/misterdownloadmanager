package com.misterdownloadmanager.android

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import java.io.File
import java.util.concurrent.TimeUnit

/**
 * What a page says of itself while its picture is black ([LitPoints.ASK]), asked of small pages in
 * a real browser: a light page names its points, and a page that is black on purpose never does,
 * whatever makes it black (#2736).
 *
 * The browser is Chrome without a window, with a profile of its own: `CHROME_BIN`, or the one on
 * the PATH (GitHub's Linux runners have it). Without one this is skipped, but never in CI.
 */
class BlackPageAskTest {
    private val words = "<p>" + "Some words of a page. ".repeat(40) + "</p>"
    private val fixed = "position:fixed;inset:0;"
    private val over = "${fixed}width:100%;height:100%;"

    /** Pages that aren't black: every point of theirs is light. */
    private val light = mapOf(
        "no colour of its own" to page("", words),
        "one word" to page("body{background:#fff}", "<p>Hi</p>"),
        "grey" to page("body{background:#eee}", words),
        "dark, not black" to page("body{background:#121212;color:#ddd}", words),
        "see-through layer" to page("body{background:#fff}", "$words<div style='$over'></div>"),
    )

    /** Pages whose picture is, or may be, black by their own doing: none of their points counts. */
    private val black = mapOf(
        "black" to page("body{background:#000;color:#000}", words),
        "nearly black" to page("body{background:#101010;color:#888}", words),
        "black root" to page("html{background:#000}main{opacity:0;background:#fff;height:200vh}", "<main>$words</main>"),
        "layer" to page("body{background:#fff}", "$words<div style='${over}background:#000'></div>"),
        "layer no touch reaches" to page("body{background:#fff}", "$words<div style='${over}background:#000;pointer-events:none'></div>"),
        "::before" to page("body{background:#fff}body::before{content:'';${fixed}background:#000}", words),
        "filter" to page("html{background:#fff;filter:invert(1)}", words),
        "blend" to page("body{background:#fff}", "$words<div style='${over}background:#fff;mix-blend-mode:difference'></div>"),
        "gradient" to page("body{background:#fff}", "$words<div style='${over}background:linear-gradient(#000,#000)'></div>"),
        "video" to page("body{background:#fff}", "$words<video style='$over'></video>"),
        "canvas" to page("body{background:#fff}", "$words<canvas style='$over'></canvas>"),
        "frame" to page("body{background:#fff}", "$words<iframe style='${over}border:0'></iframe>"),
        "picture" to page("body{background:#fff}", "$words<svg style='$over'><rect width='100%' height='100%'/></svg>"),
        "shadow tree" to page(
            "body{background:#fff}",
            "$words<x-veil></x-veil><script>customElements.define('x-veil',class extends HTMLElement{connectedCallback(){" +
                "this.attachShadow({mode:'closed'}).innerHTML='<div style=\"${over}background:#000\"></div>'}})</script>",
        ),
        "dialog" to page("body{background:#fff}dialog::backdrop{background:#000}", "$words<dialog id='d'></dialog><script>d.showModal()</script>"),
        "no words" to page("body{background:#fff}", "<div></div>"),
    )

    private fun page(css: String, body: String) =
        "<!doctype html><html><head><style>$css</style></head><body>$body</body></html>"

    @Test
    fun `a light page names its points, and one black on purpose never does`() {
        val chrome = browser()
        assertTrue("CI needs Chrome for this test", chrome != null || System.getenv("CI") == null)
        assumeTrue("no Chrome here (CHROME_BIN)", chrome != null)
        val said = ask(chrome!!, light + black)
        assertEquals("every page answered", (light + black).keys, said.keys)
        for (name in light.keys) assertEquals("$name: its points", 45, said[name]!!.split(' ').size)
        for (name in black.keys) assertEquals("$name: its points", "", said[name])
        // As WebView hands the two over.
        assertTrue(LitPoints.inside("\"${said["grey"]}\"", 1f))
        assertEquals(false, LitPoints.inside("\"${said["layer"]}\"", 1f))
    }

    private fun browser(): File? {
        System.getenv("CHROME_BIN")?.let { return File(it) }
        val names = listOf("google-chrome", "google-chrome-stable", "chromium", "chromium-browser")
        return System.getenv("PATH").orEmpty().split(File.pathSeparator)
            .flatMap { dir -> names.map { File(dir, it) } }.firstOrNull { it.canExecute() }
    }

    /** Each page in a frame the size of a phone's screen, all on one page; what each answered, by name. */
    private fun ask(chrome: File, pages: Map<String, String>): Map<String, String> {
        val dir = kotlin.io.path.createTempDirectory("mdm-black-page").toFile()
        try {
            val frames = pages.values.joinToString("") {
                "<iframe class='page' style='width:412px;height:720px' srcdoc=\"${it.replace("&", "&amp;").replace("\"", "&quot;")}\"></iframe>"
            }
            val all = File(dir, "pages.html").apply {
                writeText(
                    "<!doctype html><html><body>$frames<script type='text/plain' id='ask'>${LitPoints.ASK}</script>" +
                        "<script>onload=function(){var out='';document.querySelectorAll('.page').forEach(function(f){" +
                        "out+='['+f.contentWindow.eval(document.getElementById('ask').textContent)+']'});" +
                        "document.body.textContent='SAID'+out+'END'}</script></body></html>",
                )
            }
            val out = File(dir, "out.txt")
            val run = ProcessBuilder(
                chrome.path, "--headless", "--no-sandbox", "--disable-gpu", "--no-first-run",
                "--user-data-dir=${File(dir, "profile")}", "--dump-dom", all.toURI().toString(),
            ).redirectOutput(out).redirectError(File(dir, "err.txt")).start()
            if (!run.waitFor(180, TimeUnit.SECONDS)) {
                run.destroyForcibly()
                throw AssertionError("Chrome gave no answer in 180 s")
            }
            val said = out.readText().substringAfter("SAID", "").substringBefore("END", "")
            assertTrue("Chrome's answer: ${out.readText().take(500)}", said.isNotEmpty())
            return pages.keys.zip(said.removeSurrounding("[", "]").split("][")).toMap()
        } finally {
            dir.deleteRecursively()
        }
    }
}
