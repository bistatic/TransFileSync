package com.cospace.filetrans

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import com.cospace.filetrans.ui.MainScreen
import com.cospace.filetrans.ui.theme.TransFileSyncTheme

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContent {
            TransFileSyncTheme {
                MainScreen()
            }
        }
    }
}
