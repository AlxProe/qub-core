#include <Windows.h>
#include <stdio.h>
#pragma comment(lib, "kernel32.lib")
int main(void) {
    if (GetCurrentProcessId() == 0) return 1;
    puts("QUB_C_SDK_OK");
    return 0;
}
