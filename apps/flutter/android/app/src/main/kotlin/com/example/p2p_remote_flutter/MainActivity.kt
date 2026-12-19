package com.example.p2p_remote_flutter

import android.os.Bundle
import android.util.Log
import android.view.WindowManager
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.MethodChannel

class MainActivity : FlutterActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        bindPrdeskJniEnv()
        super.onCreate(savedInstanceState)
    }

    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {
        super.configureFlutterEngine(flutterEngine)
        MethodChannel(flutterEngine.dartExecutor.binaryMessenger, SCREEN_CHANNEL)
            .setMethodCallHandler { call, result ->
                when (call.method) {
                    "keepScreenOn" -> {
                        val enabled = call.arguments as? Boolean ?: false
                        if (enabled) {
                            window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
                        } else {
                            window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
                        }
                        result.success(null)
                    }
                    else -> result.notImplemented()
                }
            }
    }

    private fun bindPrdeskJniEnv() {
        try {
            System.loadLibrary("pr_ffi")
            val rc = prdeskAndroidBindJniEnv()
            if (rc != 0) {
                Log.w(TAG, "prdesk Android JNIEnv bind failed: rc=$rc")
            }
        } catch (err: UnsatisfiedLinkError) {
            Log.w(TAG, "libpr_ffi.so unavailable; Android AudioTrack disabled", err)
        }
    }

    private external fun prdeskAndroidBindJniEnv(): Int

    companion object {
        private const val TAG = "MainActivity"
        private const val SCREEN_CHANNEL = "p2p_remote/screen"
    }
}
