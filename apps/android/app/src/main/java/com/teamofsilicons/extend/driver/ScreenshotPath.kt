package com.teamofsilicons.extend.driver

/**
 * How `screenshot` captures the screen on this Android version. Accessibility screenshots
 * (`AccessibilityService.takeScreenshot`) exist from Android 11; before that, and whenever the
 * accessibility service isn't connected, Android debugging's `screencap` does it. Neither: the
 * device doesn't report `screen.capture`, with the reason.
 */
enum class ScreenshotPath {
    ACCESSIBILITY, ADB, NONE;

    companion object {
        /** Accessibility screenshots need API 30. */
        const val ACCESSIBILITY_SDK = 30

        fun choose(sdk: Int, a11yConnected: Boolean, adbConnected: Boolean): ScreenshotPath = when {
            sdk >= ACCESSIBILITY_SDK && a11yConnected -> ACCESSIBILITY
            adbConnected -> ADB
            else -> NONE
        }
    }
}

/**
 * The file a screenshot is sent as. A name that ends in `.webp` asks for lossless WebP, less than half
 * a PNG; any other gets a PNG, because earlier CLIs save what comes under the name their caller chose.
 */
object ScreenshotFormat {
    /** `Bitmap.CompressFormat.WEBP_LOSSLESS` came with Android 11. */
    const val WEBP_SDK = 30

    fun nameFor(asked: String, sdk: Int): String {
        val lower = asked.lowercase()
        return if (lower.endsWith(".png") || lower.endsWith(".webp") && sdk >= WEBP_SDK) asked else "$asked.png"
    }
}
