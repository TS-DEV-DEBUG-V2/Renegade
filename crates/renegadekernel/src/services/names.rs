// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/names.rs
//   Part of: renegadekernel - Horizon OS, high level: threads, memory, IPC and all services
//
//   This file is part of Renegade, an emulator for the Nintendo Switch that is written in Rust and
//   runs on Windows and Linux. All of the console's system software is recreated at a high level,
//   guest code is compiled while it runs, and all graphics go through WebGPU.
//
//   Renegade is free software: you can redistribute it and/or modify it under the terms of version 3
//   of the GNU Affero General Public License, as published by the Free Software Foundation. If you
//   let others use a changed version, also over a network, you have to offer them its source code
//   under the same license.
//
//   Renegade is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without
//   even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU
//   Affero General Public License for more details: <https://www.gnu.org/licenses/agpl-3.0.html>.
//
//   Renegade does not enable piracy. It contains no games, no keys, no firmware and no code of
//   Nintendo, and it does not decrypt anything. Only use games that you dumped from your own console.
//   Renegade is not affiliated with, or endorsed by, Nintendo. Nintendo Switch is their trademark.
//
//   SPDX-License-Identifier: AGPL-3.0-only
//
// ==================================================================================================

//! Names of service commands, for the log. They follow Switchbrew.

/// By the name that Renegade gives a service.
pub fn command(service: &str, command: u32) -> Option<&'static str> {
    let names: &[(u32, &'static str)] = match service {
        "sm:" => &[(0, "RegisterClient"), (1, "GetServiceHandle"), (2, "RegisterService"), (3, "UnregisterService")],
        "fsp-srv" => &[
            (1, "SetCurrentProcess"),
            (2, "OpenDataFileSystemByCurrentProcess"),
            (11, "OpenBisFileSystem"),
            (18, "OpenSdCardFileSystem"),
            (51, "OpenSaveDataFileSystem"),
            (60, "OpenSaveDataInfoReader"),
            (61, "OpenSaveDataInfoReaderBySaveDataSpaceId"),
            (200, "OpenDataStorageByCurrentProcess"),
            (201, "OpenDataStorageByProgramId"),
            (202, "OpenDataStorageByDataId"),
            (203, "OpenPatchDataStorageByCurrentProcess"),
            (1005, "GetGlobalAccessLogMode"),
        ],
        "file system" => &[
            (0, "CreateFile"),
            (1, "DeleteFile"),
            (2, "CreateDirectory"),
            (3, "DeleteDirectory"),
            (4, "DeleteDirectoryRecursively"),
            (5, "RenameFile"),
            (6, "RenameDirectory"),
            (7, "GetEntryType"),
            (8, "OpenFile"),
            (9, "OpenDirectory"),
            (10, "Commit"),
            (11, "GetFreeSpaceSize"),
            (12, "GetTotalSpaceSize"),
            (13, "CleanDirectoryRecursively"),
            (14, "GetFileTimeStampRaw"),
        ],
        "file" | "storage" => &[(0, "Read"), (1, "Write"), (2, "Flush"), (3, "SetSize"), (4, "GetSize"), (5, "OperateRange")],
        "folder" => &[(0, "Read"), (1, "GetEntryCount")],
        "acc" => &[
            (0, "GetUserCount"),
            (1, "GetUserExistence"),
            (2, "ListAllUsers"),
            (3, "ListOpenUsers"),
            (4, "GetLastOpenedUser"),
            (5, "GetProfile"),
            (51, "TrySelectUserWithoutInteraction"),
            (100, "InitializeApplicationInfoV0"),
            (101, "GetBaasAccountManagerForApplication"),
            (140, "InitializeApplicationInfo"),
        ],
        "acc profile" => &[(0, "Get"), (1, "GetBase"), (10, "GetImageSize"), (11, "LoadImage")],
        "apm" => &[(0, "OpenSession"), (1, "GetPerformanceMode")],
        "appletOE" => &[(0, "OpenApplicationProxy")],
        "applet proxy" => &[
            (0, "GetCommonStateGetter"),
            (1, "GetSelfController"),
            (2, "GetWindowController"),
            (3, "GetAudioController"),
            (4, "GetDisplayController"),
            (11, "GetLibraryAppletCreator"),
            (20, "GetApplicationFunctions"),
            (1000, "GetDebugFunctions"),
        ],
        "applet common state" => &[
            (0, "GetEventHandle"),
            (1, "ReceiveMessage"),
            (5, "GetOperationMode"),
            (6, "GetPerformanceMode"),
            (9, "GetCurrentFocusState"),
            (60, "GetDefaultDisplayResolution"),
            (61, "GetDefaultDisplayResolutionChangeEvent"),
        ],
        "applet self controller" => &[
            (1, "LockExit"),
            (2, "UnlockExit"),
            (10, "SetScreenShotPermission"),
            (11, "SetOperationModeChangedNotification"),
            (12, "SetPerformanceModeChangedNotification"),
            (13, "SetFocusHandlingMode"),
            (14, "SetRestartMessageEnabled"),
            (16, "SetOutOfFocusSuspendingEnabled"),
            (40, "CreateManagedDisplayLayer"),
            (68, "SetAutoSleepDisabled"),
            (91, "GetAccumulatedSuspendedTickChangedEvent"),
        ],
        "applet library creator" => &[
            (0, "CreateLibraryApplet"),
            (10, "CreateStorage"),
            (11, "CreateTransferMemoryStorage"),
        ],
        "library applet" => &[
            (0, "GetAppletStateChangedEvent"),
            (1, "IsCompleted"),
            (10, "Start"),
            (30, "GetResult"),
            (100, "PushInData"),
            (101, "PopOutData"),
            (103, "PushInteractiveInData"),
            (104, "PopInteractiveOutData"),
        ],
        "ldr:ro" => &[(0, "MapManualLoadModuleMemory"), (1, "UnmapManualLoadModuleMemory"), (2, "RegisterModuleInfo")],
        "hwopus" => &[(0, "OpenHardwareOpusDecoder"), (1, "GetWorkBufferSize"), (4, "OpenHardwareOpusDecoderEx")],
        "applet window controller" => &[(1, "GetAppletResourceUserId"), (10, "AcquireForegroundRights")],
        "application functions" => &[
            (1, "PopLaunchParameter"),
            (20, "EnsureSaveData"),
            (21, "GetDesiredLanguage"),
            (22, "SetTerminateResult"),
            (23, "GetDisplayVersion"),
            (40, "NotifyRunning"),
            (50, "GetPseudoDeviceId"),
            (66, "InitializeGamePlayRecording"),
            (67, "SetGamePlayRecordingState"),
        ],
        "audren" => &[(0, "OpenAudioRenderer"), (1, "GetWorkBufferSize"), (2, "GetAudioDeviceService")],
        "audio renderer" => &[
            (0, "GetSampleRate"),
            (1, "GetSampleCount"),
            (2, "GetMixBufferCount"),
            (3, "GetState"),
            (4, "RequestUpdate"),
            (5, "Start"),
            (6, "Stop"),
            (7, "QuerySystemEvent"),
            (10, "RequestUpdateAuto"),
        ],
        "bsd" => &[
            (0, "RegisterClient"),
            (1, "StartMonitoring"),
            (2, "Socket"),
            (6, "Poll"),
            (8, "Recv"),
            (10, "Send"),
            (12, "Accept"),
            (13, "Bind"),
            (14, "Connect"),
            (18, "Listen"),
            (21, "SetSockOpt"),
            (26, "Close"),
        ],
        "hid" => &[
            (0, "CreateAppletResource"),
            (1, "ActivateDebugPad"),
            (11, "ActivateTouchScreen"),
            (21, "ActivateMouse"),
            (31, "ActivateKeyboard"),
            (66, "StartSixAxisSensor"),
            (67, "StopSixAxisSensor"),
            (100, "SetSupportedNpadStyleSet"),
            (102, "SetSupportedNpadIdType"),
            (103, "ActivateNpad"),
            (109, "ActivateNpadWithRevision"),
            (120, "SetNpadJoyHoldType"),
            (128, "SetNpadHandheldActivationMode"),
            (200, "GetVibrationDeviceInfo"),
            (201, "SendVibrationValue"),
            (203, "CreateActiveVibrationDeviceList"),
            (206, "SendVibrationValues"),
        ],
        "hid applet resource" => &[(0, "GetSharedMemoryHandle")],
        "nifm" => &[(4, "CreateGeneralServiceOld"), (5, "CreateGeneralService")],
        "nifm general" => &[
            (4, "CreateRequest"),
            (5, "GetCurrentNetworkProfile"),
            (12, "GetCurrentIpAddress"),
            (18, "GetInternetConnectionStatus"),
        ],
        "nvdrv" => &[
            (0, "Open"),
            (1, "Ioctl"),
            (2, "Close"),
            (3, "Initialize"),
            (4, "QueryEvent"),
            (8, "SetAruid"),
            (11, "Ioctl2"),
            (12, "Ioctl3"),
        ],
        "pl" => &[
            (0, "RequestLoad"),
            (1, "GetLoadState"),
            (2, "GetSize"),
            (3, "GetSharedMemoryAddressOffset"),
            (4, "GetSharedMemoryNativeHandle"),
            (5, "GetSharedFontInOrderOfPriority"),
        ],
        "psm" => &[(0, "GetBatteryChargePercentage"), (1, "GetChargerType"), (7, "OpenSession")],
        "set" => &[(0, "GetLanguageCode"), (1, "GetAvailableLanguageCodes"), (4, "GetRegionCode")],
        "time" => &[
            (0, "GetStandardUserSystemClock"),
            (1, "GetStandardNetworkSystemClock"),
            (2, "GetStandardSteadyClock"),
            (3, "GetTimeZoneService"),
            (4, "GetStandardLocalSystemClock"),
            (20, "GetSharedMemoryNativeHandle"),
        ],
        "time zone" => &[(101, "ToCalendarTimeWithMyRule"), (202, "ToPosixTimeWithMyRule")],
        "vi" => &[(2, "GetDisplayService")],
        "vi application" => &[
            (100, "GetRelayService"),
            (101, "GetSystemDisplayService"),
            (102, "GetManagerDisplayService"),
            (103, "GetIndirectDisplayTransactionService"),
            (1010, "OpenDisplay"),
            (1020, "CloseDisplay"),
            (2020, "OpenLayer"),
            (2021, "CloseLayer"),
            (2030, "CreateStrayLayer"),
            (2101, "SetLayerScalingMode"),
            (5202, "GetDisplayVsyncEvent"),
        ],
        "vi binder" => &[(0, "TransactParcel"), (1, "AdjustRefcount"), (2, "GetNativeHandle"), (3, "TransactParcelAuto")],
        _ => &[],
    };
    names.iter().find(|n| n.0 == command).map(|n| n.1)
}
