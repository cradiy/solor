package dev.solor.android

import android.content.Context
import android.os.Looper

@Suppress("UNUSED_PARAMETER")
internal fun createVideoEngine(context: Context, looper: Looper, events: PlaybackEvents): PlaybackEngine =
    error("The Android host was built without Solor video support")
