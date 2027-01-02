package app.rove.platform

import app.rove.ffi.AlbumOrder
import app.rove.ffi.AppPaths
import app.rove.ffi.CoreEvent
import app.rove.ffi.CoreEventListener
import app.rove.ffi.CoreException
import app.rove.ffi.PageAnswer
import app.rove.ffi.RoveCore
import app.rove.ffi.TrackOrder
import app.rove.ffi.ViewKind
import app.rove.ffi.ViewRows
import java.util.Locale
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit

/**
 * Spike S1, the Kotlin half: how long a page of 200 rows and an event take until Kotlin has them.
 *
 * `crates/ffi/examples/page_bench.rs` makes the library and measures the Rust half. This file uses nothing of
 * Android, so it also runs on a desktop JVM. Each line of the result is one row of a Markdown table,
 * in microseconds.
 */
class PageBench(private val directory: String) {
    /** The operation and the time at which its end arrived here. */
    private val arrivals = LinkedBlockingQueue<Pair<ULong, Long>>()

    suspend fun run(): List<String> {
        val listener = object : CoreEventListener {
            override fun onEvent(event: CoreEvent) {
                val now = System.nanoTime()
                if (event is CoreEvent.OperationFinished) arrivals.put(event.op to now)
            }
        }
        val paths = AppPaths(directory, directory, directory, directory)
        val core = RoveCore.open(paths, secrets = null, listener)
        try {
            return listOf(
                calls(core),
                events(core),
                pages(core, "Tracks by title", ViewKind.Tracks(TrackOrder.TITLE)),
                pages(core, "Tracks by date", ViewKind.Tracks(TrackOrder.RECENTLY_ADDED)),
                pages(core, "Albums by artist", ViewKind.Albums(AlbumOrder.ARTIST)),
                pages(core, "Artists", ViewKind.Artists),
            )
        } finally {
            core.shutdown()
        }
    }

    /** The cheapest call there is, which shows what crossing the border costs. */
    private fun calls(core: RoveCore): String {
        val unknown = 0uL
        repeat(WARM_UP) { core.cancel(unknown) }
        return row("Empty call, average of $BATCH", List(SAMPLES) { time { repeat(BATCH) { core.cancel(unknown) } } / BATCH })
    }

    /**
     * From the call that starts an operation until its last event is here. The operation fails at once, because the
     * source does not exist, so nearly all of it is the way there and back.
     */
    private suspend fun events(core: RoveCore): String {
        val times = List(WARM_UP + SAMPLES) {
            val op = core.newOperation()
            val start = System.nanoTime()
            try {
                core.checkSource(op, "no-such-source")
                error("the source does not exist")
            } catch (_: CoreException.NotFound) {
                val (ended, arrived) = checkNotNull(arrivals.poll(10, TimeUnit.SECONDS)) { "the event is missing" }
                check(ended == op)
                arrived - start
            }
        }
        return row("Operation until its event", times.drop(WARM_UP))
    }

    private suspend fun pages(core: RoveCore, name: String, kind: ViewKind): String {
        val view = core.openView(kind)
        val last = view.total.toLong() - PAGE
        check(last > 0) { "the library is too small" }
        val times = List(WARM_UP + SAMPLES) { sample ->
            // From the first page to the last in even steps.
            val offset = (last * sample / (WARM_UP + SAMPLES - 1)).toUInt()
            time {
                val answer = core.page(view.id, view.version, offset, PAGE.toUInt())
                check(answer is PageAnswer.Page && answer.rows.size == PAGE)
            }
        }
        core.closeView(view.id)
        return row("$name, $PAGE of ${view.total} rows", times.drop(WARM_UP))
    }

    private val ViewRows.size: Int
        get() = when (this) {
            is ViewRows.Tracks -> rows.size
            is ViewRows.Albums -> rows.size
            is ViewRows.Artists -> rows.size
            is ViewRows.Playlists -> rows.size
            is ViewRows.Mixes -> rows.size
        }

    private inline fun time(work: () -> Unit): Long {
        val start = System.nanoTime()
        work()
        return System.nanoTime() - start
    }

    private fun row(name: String, times: List<Long>): String {
        val sorted = times.sorted()
        val at = { percent: Int -> "%.1f".format(Locale.ROOT, sorted[(sorted.size - 1) * percent / 100] / 1e3) }
        return "| $name | ${at(50)} | ${at(95)} | ${at(100)} |"
    }

    private companion object {
        const val PAGE = 200
        const val SAMPLES = 300
        const val WARM_UP = 100
        const val BATCH = 100
    }
}
