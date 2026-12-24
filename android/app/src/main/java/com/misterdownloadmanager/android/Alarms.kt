package com.misterdownloadmanager.android

import android.app.Activity
import android.app.AlarmManager
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.ActivityNotFoundException
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.PowerManager
import android.util.Log
import androidx.core.app.NotificationCompat
import org.json.JSONObject

/**
 * The Scheduler's start time (#2476, #2515): an alarm that starts the queue whether MDM is open,
 * in the background or closed, with the screen off and in Doze.
 *
 * Android 14 and later block an app's screen from opening by itself from the background, even
 * from an alarm clock's alarm (BAL_BLOCK), so the alarm doesn't open MDM: it goes to
 * [AlarmReceiver], which starts MDM's foreground download service ([TransferService]), as
 * Android lets an app that may set exact alarms do from one. The service starts the app without a
 * screen ([Headless]) when it isn't running in this process, or tells the app that runs; the
 * app's own Scheduler then starts the queue at its start time, once, as it would with its screen
 * open. Its downloads go on in that service, with their notifications, the queue's stop time
 * stops them, and the app ends once nothing runs.
 *
 * The alarm is an alarm clock's (exact; it also brings the phone out of Doze) when Settings →
 * Alarms & reminders allows MDM's exact alarms (Android 12 and later ask the person; Android 14
 * and later don't allow them by themselves). Without them Android lets MDM start no service
 * from the background: the alarm is an inexact one from the start time on, and posts a notice
 * whose tap opens MDM and starts the queue ([dueNotice]). The app says so where the start time
 * is set (crates/app/src/phonesystem.rs).
 *
 * The alarm, the queue and the notices' words (in the app's language) are kept, so a restart of
 * the phone or an update of the app sets the alarm again ([rearm]).
 */
object Alarms {
    /** Android's shortest window for an inexact alarm (shorter ones are made this long). */
    private const val WINDOW = 10 * 60 * 1000L

    /** The alarm's broadcast, to [AlarmReceiver] only (not exported). */
    const val ACTION_ALARM = "com.misterdownloadmanager.android.QUEUE_ALARM"

    /** The due notice's tap: MainActivity starts the queue named in [EXTRA_QUEUE], if it is due ([dueQueue]). */
    const val ACTION_START_QUEUE = "com.misterdownloadmanager.android.START_QUEUE"
    const val EXTRA_QUEUE = "queue"

    /** The due notice's id: apart from the ongoing one (1) and the downloads' (1000 and up). */
    private const val NOTICE_ID = 900

    private fun prefs(context: Context) = context.getSharedPreferences("alarm", Context.MODE_PRIVATE)

    private fun operation(context: Context): PendingIntent = PendingIntent.getBroadcast(
        context, 1,
        Intent(context, AlarmReceiver::class.java).setAction(ACTION_ALARM),
        PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
    )

    /** Whether exact alarms may be set: always before Android 12. */
    fun exactAllowed(context: Context): Boolean =
        Build.VERSION.SDK_INT < Build.VERSION_CODES.S ||
            context.getSystemService(AlarmManager::class.java).canScheduleExactAlarms()

    /**
     * The app's alarm: `times` "at,start" (seconds since 1970, UTC: when it goes off, a minute
     * before the start, and the start), for `queue`, with its notices' `words` (JSON); null
     * cancels it. Answers `exact`, `inexact` (Alarms & reminders not allowed) or `off`.
     */
    fun wakeAt(context: Context, times: String?, queue: String?, words: String?): String {
        val am = context.getSystemService(AlarmManager::class.java)
        am.cancel(operation(context))
        // An earlier build's alarm opened the activity (blocked from the background): gone.
        PendingIntent.getActivity(
            context, 1, Intent(context, MainActivity::class.java),
            PendingIntent.FLAG_NO_CREATE or PendingIntent.FLAG_IMMUTABLE,
        )?.let { am.cancel(it) }
        val t = parseTimes(times)
        if (t == null) {
            prefs(context).edit().clear().apply()
            dues(context).edit().clear().apply()
            return "off"
        }
        prefs(context).edit()
            .putLong("at", t.at)
            .putLong("start", t.start)
            .putString("queue", queue)
            .putString("words", words)
            .apply()
        return set(context, t.at, t.start)
    }

    private fun set(context: Context, at: Long, start: Long): String {
        val am = context.getSystemService(AlarmManager::class.java)
        val pi = operation(context)
        if (exactAllowed(context)) {
            // Its "show" intent (the clock's alarm icon, in some launchers) opens the app.
            am.setAlarmClock(AlarmManager.AlarmClockInfo(at * 1000, Notices.openApp(context)), pi)
            return "exact"
        }
        // Without the permission no service may start from it: it comes from the start on, to
        // post the due notice (unless MDM is in front, whose Scheduler starts the queue).
        am.setWindow(AlarmManager.RTC_WAKEUP, start * 1000, WINDOW, pi)
        return "inexact"
    }

    /**
     * The phone restarted, the app was updated, or Alarms & reminders was allowed: the kept
     * alarm is set again (exact now, if it was just allowed). A start that passed while the phone
     * was off isn't made up for: the app starts a moment later without a screen only to work out
     * the queues' next start, and sets that.
     */
    fun rearm(context: Context) {
        val p = prefs(context)
        val plan = rearmPlan(p.getLong("at", 0), p.getLong("start", 0), System.currentTimeMillis() / 1000)
            ?: return
        if (plan.start > 0) {
            Log.i("mdm", "the Scheduler's alarm is set again")
        } else {
            Log.i("mdm", "the Scheduler's start passed while the phone was off: the next one is worked out")
            p.edit().putLong("at", plan.at).putLong("start", 0).apply()
        }
        set(context, plan.at, if (plan.start > 0) plan.start else plan.at)
    }

    /** An alarm to set: when it goes off, and the queue's start (0: only the next start to work out). */
    data class Plan(val at: Long, val start: Long)

    /**
     * What [rearm] sets for the kept alarm (`at`, `start`; seconds since 1970, UTC) at `now`:
     * the same alarm while its start is to come (a moment from now if its time passed meanwhile),
     * else one a minute from now that only works out the next start; null when none was kept.
     */
    fun rearmPlan(at: Long, start: Long, now: Long): Plan? = when {
        at <= 0 && start <= 0 -> null
        start > now -> Plan(maxOf(at, now + 5), start)
        else -> Plan(now + 60, 0)
    }

    /** "at,start" as the app gives them ([wakeAt]); null when they aren't two numbers. */
    fun parseTimes(times: String?): Plan? {
        val t = times?.split(',')?.mapNotNull { it.trim().toLongOrNull() } ?: return null
        return if (t.size == 2) Plan(t[0], t[1]) else null
    }

    /**
     * The alarm went off: the queue's start is near (`start` 0: only the next start to work
     * out, [rearm]). In front, the app's own Scheduler starts it; otherwise MDM's foreground
     * download service starts, and with it the queue, or, where Android refuses that (no exact
     * alarms, or Android 15's daily time for data sync spent), a notice offers it.
     */
    fun wentOff(context: Context) {
        val p = prefs(context)
        val at = p.getLong("at", 0)
        val start = p.getLong("start", 0)
        Log.i("mdm", "the Scheduler's alarm went off")
        // Should MDM be closed in the minute before the start (swiped away from the recent apps
        // just then), the start still comes: the same alarm again, at the start itself.
        if (start > System.currentTimeMillis() / 1000 + 1) set(context, start, start)
        if (MainActivity.inFront) {
            Headless.alarm(at, start)
            return
        }
        try {
            TransferService.begin(context, ACTION_ALARM)
        } catch (e: Exception) {
            // ForegroundServiceStartNotAllowedException (Android 12 and later).
            Log.w("mdm", "Android doesn't let MDM start the queue in the background: a notice offers it", e)
            if (start > 0) dueNotice(context)
            // The app, running in the background, still ticks through the start while it can.
            Headless.alarm(at, start)
        }
    }

    /**
     * In [TransferService], once in the foreground: the phone kept awake until the start, and
     * the app started or told.
     */
    fun inService(context: Context) {
        val p = prefs(context)
        holdAwake(context, p.getLong("start", 0))
        Headless.start(context, p.getLong("at", 0), p.getLong("start", 0))
    }

    /** The CPU kept awake from the alarm through the start ([holdAwake]). */
    private var awake: PowerManager.WakeLock? = null

    /**
     * The phone's processor kept awake until a little after the start (`start`, seconds since
     * 1970, UTC; at most 10 minutes): the alarm's own hold ends with [AlarmReceiver], and a phone
     * with its screen off would sleep through the minute before the start. Android honours it
     * in Doze for an app with a foreground service. The queue's downloads then hold their own
     * ([Locks]).
     */
    @Synchronized
    private fun holdAwake(context: Context, start: Long) {
        val now = System.currentTimeMillis() / 1000
        val secs = ((if (start > 0) start else now) - now + 30).coerceIn(30, 600)
        val lock = awake ?: context.getSystemService(PowerManager::class.java)
            .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "mdm:queue start")
            .also {
                it.setReferenceCounted(false)
                awake = it
            }
        lock.acquire(secs * 1000)
    }

    /** The start has passed: the processor may sleep (unless the downloads keep it awake). */
    @Synchronized
    fun letSleep() {
        awake?.takeIf { it.isHeld }?.release()
    }

    /** What the service's notification says while the start comes (null: the app's name). */
    fun waitingLine(context: Context): String? {
        val p = prefs(context)
        if (p.getLong("start", 0) <= 0) return null
        return words(context).optString("waiting").takeIf { it.isNotEmpty() }
    }

    private fun words(context: Context): JSONObject = try {
        JSONObject(prefs(context).getString("words", null) ?: "{}")
    } catch (e: Exception) {
        JSONObject()
    }

    /** The queue's start has passed and nothing runs: the service goes, unless downloads keep it. */
    fun dueEnd(context: Context) {
        letSleep()
        if (!Transfers.wanted) TransferService.end(context)
    }

    /**
     * Android didn't let MDM start the queue by itself: a notice at the start time ("The queue
     * … is due to start", "Tap to start it now"), whose tap opens MDM and starts it.
     */
    fun dueNotice(context: Context) {
        val p = prefs(context)
        val queue = p.getString("queue", null) ?: return
        // What the tap may start ([dueQueue]), kept apart from the alarm: the app sets its next
        // alarm as it starts, maybe before the tap reaches it.
        dues(context).edit().putString("queue", queue).putLong("start", p.getLong("start", 0)).commit()
        val words = words(context)
        val open = PendingIntent.getActivity(
            context, 2,
            Intent(context, MainActivity::class.java)
                .setAction(ACTION_START_QUEUE)
                .putExtra(EXTRA_QUEUE, queue)
                .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        Transfers.channels(context)
        val notice = NotificationCompat.Builder(context, Transfers.CHANNEL_DONE)
            .setSmallIcon(R.drawable.ic_stat_download)
            .setContentTitle(words.optString("due_title").ifEmpty { context.getString(R.string.app_name) })
            .setContentText(words.optString("due_text"))
            .setCategory(NotificationCompat.CATEGORY_REMINDER)
            .setAutoCancel(true)
            .setContentIntent(open)
            .build()
        try {
            context.getSystemService(NotificationManager::class.java)?.notify(NOTICE_ID, notice)
        } catch (e: SecurityException) {
            // Notifications not allowed (Android 13 and later): nothing can be said.
            Log.w("mdm", "the queue's due notice can't be shown", e)
        }
    }

    private fun dues(context: Context) = context.getSharedPreferences("alarm-due", Context.MODE_PRIVATE)

    /**
     * Whether an [ACTION_START_QUEUE] for the queue `name` may start it. MainActivity is open to
     * every app (the launcher's), so another app could send one: only the due notice's own case
     * counts, once, whether or not its notice is still shown (its tap removes it).
     */
    fun dueQueue(context: Context, name: String?): Boolean {
        val d = dues(context)
        val ok = dueAccepted(name, d.getString("queue", null), d.getLong("start", 0), System.currentTimeMillis() / 1000)
        if (ok) d.edit().clear().commit()
        return ok
    }

    /**
     * The check behind [dueQueue]: `name` is the queue a due notice was posted for (`kept`,
     * `start` in seconds since 1970, UTC), whose start has come (two minutes' leeway for the
     * phone's clock) and is less than a day old.
     */
    fun dueAccepted(name: String?, kept: String?, start: Long, now: Long): Boolean =
        name != null && name == kept && start > 0 && start <= now + 120 && now - start < 24 * 60 * 60

    /** The due notice goes (the queue started). */
    fun clearNotice(context: Context) {
        context.getSystemService(NotificationManager::class.java)?.cancel(NOTICE_ID)
    }

    /** Settings → Alarms & reminders for MDM (Android 12 and later); false where there's none. */
    fun ask(context: Context): Boolean {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) return false
        val open = Intent(android.provider.Settings.ACTION_REQUEST_SCHEDULE_EXACT_ALARM, Uri.parse("package:${context.packageName}"))
        if (context !is Activity) open.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        return try {
            context.startActivity(open)
            true
        } catch (e: ActivityNotFoundException) {
            false
        }
    }
}

/**
 * The Scheduler's alarm ([Alarms.ACTION_ALARM], from MDM's own pending intent only: not
 * exported), and the system's news that alarms must be set again: the phone restarted
 * (BOOT_COMPLETED), the app updated (MY_PACKAGE_REPLACED), Alarms & reminders allowed. Those
 * come from the system, which reaches a receiver that isn't exported.
 */
class AlarmReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val app = context.applicationContext
        when (intent.action) {
            Alarms.ACTION_ALARM -> Alarms.wentOff(app)
            Intent.ACTION_BOOT_COMPLETED,
            Intent.ACTION_MY_PACKAGE_REPLACED,
            AlarmManager.ACTION_SCHEDULE_EXACT_ALARM_PERMISSION_STATE_CHANGED,
            -> Alarms.rearm(app)
        }
    }
}

/**
 * The app without a screen, for the Scheduler's alarm (#2515): libmdm.so loaded in MDM's
 * foreground download service and started there (crates/app/src/android.rs `run_headless`).
 * MainActivity opened meanwhile ends it and starts the app again in a new process, as after a
 * screen closed with downloads going on.
 */
object Headless {
    /** libmdm.so runs the app without a screen in this process. */
    @Volatile
    var running = false
        private set

    /** Whether libmdm.so runs the app in this process, with its screen or without. */
    private val native: Boolean
        get() = running || MainActivity.nativeStarted

    /** The app that runs is told of the alarm; with none, it starts without a screen. */
    fun start(context: Context, at: Long, start: Long) {
        if (native) {
            nativeAlarm(at, start)
            return
        }
        try {
            System.loadLibrary("mdm")
            Platform.init(context)
            running = nativeStart(context.applicationContext, Platform, at, start) != 0
        } catch (e: Throwable) {
            Log.e("mdm", "the app couldn't start for the queue", e)
        }
        if (!running) {
            Log.w("mdm", "the app didn't start for the queue: a notice offers it")
            if (start > 0) Alarms.dueNotice(context)
            TransferService.end(context)
        }
    }

    /** The app that runs in this process, if any, ticks through the start. */
    fun alarm(at: Long, start: Long) {
        if (native) nativeAlarm(at, start)
    }

    private external fun nativeStart(context: Context, platform: Any, at: Long, start: Long): Int

    private external fun nativeAlarm(at: Long, start: Long)
}
