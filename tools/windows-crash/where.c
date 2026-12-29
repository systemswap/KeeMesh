/* Runs a program under Windows and says where it crashes.
 *
 *   where.exe <seconds> <program> [arguments]
 *
 * Prints the exception and the calls that led to it as module+offset. symbols.py turns the
 * offsets of the program into names. Ends with 0 if the program was still there after the time,
 * with 1 if it has crashed and with 2 if it has ended by itself. */
#include <windows.h>
#include <dbghelp.h>
#include <psapi.h>
#include <stdio.h>
#include <stdlib.h>
#include <wchar.h>

static void print_place(HANDLE process, DWORD64 address)
{
    char buffer[sizeof(SYMBOL_INFO) + 256] = {0};
    SYMBOL_INFO *symbol = (SYMBOL_INFO *)buffer;
    WCHAR path[MAX_PATH] = L"?";
    DWORD64 base = SymGetModuleBase64(process, address), offset = 0;
    if (base)
        GetModuleFileNameExW(process, (HMODULE)(ULONG_PTR)base, path, MAX_PATH);
    const WCHAR *name = wcsrchr(path, L'\\');
    printf("  %ls+0x%llx", name ? name + 1 : path, base ? address - base : address);
    symbol->SizeOfStruct = sizeof(SYMBOL_INFO);
    symbol->MaxNameLen = 255;
    if (SymFromAddr(process, address, &offset, symbol))
        printf(" %s+0x%llx", symbol->Name, offset);
    printf("\n");
}

static void print_crash(HANDLE process, DWORD thread_id, const EXCEPTION_RECORD *record)
{
    printf("exception 0x%08lx", record->ExceptionCode);
    if (record->ExceptionCode == EXCEPTION_ACCESS_VIOLATION && record->NumberParameters >= 2)
        printf(", %s 0x%llx", record->ExceptionInformation[0] == 0   ? "reads"
                              : record->ExceptionInformation[0] == 1 ? "writes" : "executes",
               (unsigned long long)record->ExceptionInformation[1]);
    printf(" in thread %lu\n", thread_id);
    SymSetOptions(SYMOPT_UNDNAME | SYMOPT_FAIL_CRITICAL_ERRORS);
    SymInitialize(process, "", TRUE);
    HANDLE thread = OpenThread(THREAD_ALL_ACCESS, FALSE, thread_id);
    CONTEXT *context = _aligned_malloc(sizeof(CONTEXT), 16);
    memset(context, 0, sizeof(CONTEXT));
    context->ContextFlags = CONTEXT_FULL;
    GetThreadContext(thread, context);
    printf("  rax %llx rbx %llx rcx %llx rdx %llx r8 %llx r9 %llx rsp %llx\n", context->Rax,
           context->Rbx, context->Rcx, context->Rdx, context->R8, context->R9, context->Rsp);
    STACKFRAME64 frame = {0};
    frame.AddrPC.Offset = context->Rip;
    frame.AddrStack.Offset = context->Rsp;
    frame.AddrFrame.Offset = context->Rbp;
    frame.AddrPC.Mode = frame.AddrStack.Mode = frame.AddrFrame.Mode = AddrModeFlat;
    /* A call into nothing leaves only its return address. */
    if (!SymGetModuleBase64(process, context->Rip)) {
        DWORD64 back = 0;
        ReadProcessMemory(process, (void *)context->Rsp, &back, sizeof back, NULL);
        printf("  called something outside of all modules from\n");
        print_place(process, back);
        context->Rip = back;
        context->Rsp += 8;
        frame.AddrPC.Offset = context->Rip;
        frame.AddrStack.Offset = context->Rsp;
    }
    for (int depth = 0; depth < 60; depth++) {
        if (!StackWalk64(IMAGE_FILE_MACHINE_AMD64, process, thread, &frame, context, NULL,
                         SymFunctionTableAccess64, SymGetModuleBase64, NULL)
            || !frame.AddrPC.Offset)
            break;
        print_place(process, frame.AddrPC.Offset);
    }
}

int wmain(int count, WCHAR **arguments)
{
    if (count < 3)
        return 3;
    ULONGLONG end = GetTickCount64() + 1000ull * wcstoul(arguments[1], NULL, 10);
    WCHAR line[4096] = L"";
    STARTUPINFOW start = {.cb = sizeof start};
    PROCESS_INFORMATION program;
    /* A heap for debugging would hide some errors and make others. */
    SetEnvironmentVariableW(L"_NO_DEBUG_HEAP", L"1");
    for (int number = 2; number < count; number++) {
        if (wcslen(line) + wcslen(arguments[number]) + 4 > 4096)
            return 3;
        wcscat(wcscat(wcscat(line, L"\""), arguments[number]), L"\" ");
    }
    if (!CreateProcessW(NULL, line, NULL, NULL, FALSE, DEBUG_ONLY_THIS_PROCESS, NULL, NULL, &start,
                        &program)) {
        printf("cannot start it: %lu\n", GetLastError());
        return 3;
    }
    for (;;) {
        DEBUG_EVENT event;
        ULONGLONG now = GetTickCount64();
        if (now >= end || !WaitForDebugEvent(&event, (DWORD)(end - now))) {
            printf("still there\n");
            TerminateProcess(program.hProcess, 0);
            return 0;
        }
        DWORD answer = DBG_CONTINUE;
        if (event.dwDebugEventCode == EXCEPTION_DEBUG_EVENT) {
            const EXCEPTION_RECORD *record = &event.u.Exception.ExceptionRecord;
            if (record->ExceptionCode != EXCEPTION_BREAKPOINT)
                answer = DBG_EXCEPTION_NOT_HANDLED;
            if (!event.u.Exception.dwFirstChance
                || record->ExceptionCode == EXCEPTION_ACCESS_VIOLATION
                || record->ExceptionCode == EXCEPTION_STACK_OVERFLOW)
                print_crash(program.hProcess, event.dwThreadId, record);
            if (!event.u.Exception.dwFirstChance) {
                TerminateProcess(program.hProcess, record->ExceptionCode);
                fflush(stdout);
                return 1;
            }
        } else if (event.dwDebugEventCode == EXIT_PROCESS_DEBUG_EVENT) {
            printf("has ended with 0x%08lx\n", event.u.ExitProcess.dwExitCode);
            return event.u.ExitProcess.dwExitCode >= 0xC0000000 ? 1 : 2;
        } else if (event.dwDebugEventCode == CREATE_PROCESS_DEBUG_EVENT) {
            CloseHandle(event.u.CreateProcessInfo.hFile);
        } else if (event.dwDebugEventCode == LOAD_DLL_DEBUG_EVENT) {
            CloseHandle(event.u.LoadDll.hFile);
        }
        ContinueDebugEvent(event.dwProcessId, event.dwThreadId, answer);
    }
}
