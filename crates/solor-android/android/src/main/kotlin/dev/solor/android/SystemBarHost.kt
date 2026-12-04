package dev.solor.android

import android.content.res.Configuration
import android.view.View
import android.view.WindowInsetsController

internal class SystemBarHost(private val view: View) {
    private enum class Style {
        // Matches the style values sent by the Rust bridge.
        AUTOMATIC, LIGHT, DARK;

        fun darkIcons(night: Boolean): Boolean = when (this) {
            AUTOMATIC -> !night
            LIGHT -> false
            DARK -> true
        }
    }

    // Solor's default Android window theme has a light background.
    private var status = Style.DARK
    private var navigation = Style.DARK

    fun setAppearance(statusCode: Int, navigationCode: Int): Boolean {
        val nextStatus = Style.entries.getOrNull(statusCode) ?: return false
        val nextNavigation = Style.entries.getOrNull(navigationCode) ?: return false
        status = nextStatus
        navigation = nextNavigation
        apply()
        return true
    }

    fun apply() {
        val controller = view.windowInsetsController ?: return
        val night = (view.resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) ==
            Configuration.UI_MODE_NIGHT_YES
        // Android's LIGHT flags describe a light background, which takes dark icons.
        val statusFlag = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS
        val navigationFlag = WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS
        val mask = statusFlag or navigationFlag
        val appearance = (if (status.darkIcons(night)) statusFlag else 0) or
            (if (navigation.darkIcons(night)) navigationFlag else 0)
        if ((controller.systemBarsAppearance and mask) != appearance) {
            controller.setSystemBarsAppearance(appearance, mask)
        }
    }
}
