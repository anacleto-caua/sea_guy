package dev.anacleto.seaguy

import android.app.Activity
import android.content.Intent
import android.webkit.MimeTypeMap
import androidx.core.content.FileProvider
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.Plugin
import java.io.File

@InvokeArg
class OpenVideoArgs {
    lateinit var path: String
    var title: String? = null
    var positionMs: Long = 0
}

/**
 * Hands a video to an installed player (mpv-android, VLC, ...). Files in the
 * app's private storage are shared through a FileProvider content:// URI with
 * a temporary read grant, which is what other apps are allowed to open.
 */
@TauriPlugin
class PlayerPlugin(private val activity: Activity) : Plugin(activity) {
    @Command
    fun openVideo(invoke: Invoke) {
        try {
            val args = invoke.parseArgs(OpenVideoArgs::class.java)
            val file = File(args.path)
            if (!file.exists()) {
                invoke.reject("file is missing: ${args.path}")
                return
            }
            val uri = FileProvider.getUriForFile(activity, "${activity.packageName}.fileprovider", file)
            val mime = MimeTypeMap.getSingleton().getMimeTypeFromExtension(file.extension.lowercase()) ?: "video/*"

            val intent = Intent(Intent.ACTION_VIEW).apply {
                setDataAndType(uri, mime)
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                args.title?.let { putExtra("title", it) }
                if (args.positionMs > 0) {
                    // Resume point in ms. mpv-android reads it as an Int; VLC expects a
                    // Long under the same key, so VLC starts from the beginning.
                    putExtra("position", args.positionMs.toInt())
                }
            }
            activity.startActivity(Intent.createChooser(intent, "Play with").apply {
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            })
            invoke.resolve()
        } catch (ex: Exception) {
            invoke.reject(ex.message ?: "could not open a video player")
        }
    }
}
