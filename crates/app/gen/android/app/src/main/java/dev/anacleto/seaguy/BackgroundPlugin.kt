package dev.anacleto.seaguy

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.Plugin

@InvokeArg
class SetActiveArgs {
    var active: Boolean = false
    var text: String = ""
}

/** Starts/stops [DownloadService] as downloads begin and end. */
@TauriPlugin
class BackgroundPlugin(private val activity: Activity) : Plugin(activity) {
    @Command
    fun setActive(invoke: Invoke) {
        try {
            val args = invoke.parseArgs(SetActiveArgs::class.java)
            val intent = Intent(activity, DownloadService::class.java)
            if (args.active) {
                askForNotifications()
                intent.putExtra(DownloadService.EXTRA_TEXT, args.text)
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                    activity.startForegroundService(intent)
                } else {
                    activity.startService(intent)
                }
            } else {
                activity.stopService(intent)
            }
            invoke.resolve()
        } catch (ex: Exception) {
            invoke.reject(ex.message ?: "could not change the download service")
        }
    }

    /** Android 13+: without this the service runs but its notification is hidden. */
    private fun askForNotifications() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            activity.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) {
            activity.requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 4242)
        }
    }
}
