#define _GNU_SOURCE
#include <assert.h>
#include <limits.h>
#include <signal.h>
#include <unistd.h>
#include <sys/time.h>
#include <jni.h>
#include <stdio.h>

extern JNIEXPORT jint JNICALL Java_com_termux_terminal_JNI_waitFor(JNIEnv *, jclass, jint);

static volatile sig_atomic_t interrupted;

static void on_alarm(int signal_number) {
    (void) signal_number;
    interrupted = 1;
}

static pid_t spawn_child(int exit_code, int signal_number, useconds_t delay) {
    pid_t child = fork();
    assert(child >= 0);
    if (child == 0) {
        usleep(delay);
        if (signal_number) kill(getpid(), signal_number);
        _exit(exit_code);
    }
    return child;
}

int main(void) {
    assert(Java_com_termux_terminal_JNI_waitFor(NULL, NULL, spawn_child(42, 0, 0)) == 42);
    assert(Java_com_termux_terminal_JNI_waitFor(NULL, NULL, spawn_child(0, SIGKILL, 0)) == -SIGKILL);

    struct sigaction action = {0};
    action.sa_handler = on_alarm;
    sigemptyset(&action.sa_mask);
    assert(sigaction(SIGALRM, &action, NULL) == 0);
    pid_t child = spawn_child(23, 0, 400000);
    struct itimerval timer = { .it_value = { .tv_usec = 50000 } };
    assert(setitimer(ITIMER_REAL, &timer, NULL) == 0);
    assert(Java_com_termux_terminal_JNI_waitFor(NULL, NULL, child) == 23);
    assert(interrupted);
    assert(Java_com_termux_terminal_JNI_waitFor(NULL, NULL, INT_MAX) == 127);
    puts("waitFor: exit, SIGKILL, EINTR and invalid-child checks passed");
    return 0;
}
