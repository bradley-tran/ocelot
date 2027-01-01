// drive <script>… -- <script>…: reads the first ones without running them, and runs the others. Prints how long both
// took, in milliseconds.
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

#include "quickjs.h"

static double now(void) {
    struct timespec time;
    clock_gettime(CLOCK_PROCESS_CPUTIME_ID, &time);
    return time.tv_sec * 1e3 + time.tv_nsec / 1e6;
}

static char *content(const char *name, size_t *length) {
    FILE *file = fopen(name, "rb");
    if (!file) {
        perror(name);
        exit(1);
    }
    fseek(file, 0, SEEK_END);
    *length = ftell(file);
    rewind(file);
    char *text = malloc(*length + 1);
    *length = fread(text, 1, *length, file);
    text[*length] = 0;
    fclose(file);
    return text;
}

int main(int count, char **names) {
    JSRuntime *runtime = JS_NewRuntime();
    JSContext *context = JS_NewContext(runtime);
    double took[2] = {0, 0};
    int runs = 0;
    for (int i = 1; i < count; i++) {
        if (!strcmp(names[i], "--")) {
            runs = 1;
            continue;
        }
        size_t length;
        char *text = content(names[i], &length);
        double start = now();
        JSValue value = JS_Eval(context, text, length, names[i], runs ? 0 : JS_EVAL_FLAG_COMPILE_ONLY);
        // Many scripts are modules, which only the error says.
        if (!runs && JS_IsException(value)) {
            JS_FreeValue(context, JS_GetException(context));
            value = JS_Eval(context, text, length, names[i], JS_EVAL_TYPE_MODULE | JS_EVAL_FLAG_COMPILE_ONLY);
        }
        if (JS_IsException(value)) {
            const char *error = JS_ToCString(context, JS_GetException(context));
            fprintf(stderr, "%s: %s\n", names[i], error);
        } else {
            JS_FreeValue(context, value);
        }
        JSContext *other;
        while (runs && JS_ExecutePendingJob(runtime, &other) > 0) {
        }
        took[runs] += now() - start;
        free(text);
    }
    printf("read: %.0f ms, ran: %.0f ms\n", took[0], took[1]);
    return 0;
}
