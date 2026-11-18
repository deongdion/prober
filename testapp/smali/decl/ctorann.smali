# jadx #1863: constructor annotations are printed.
# jadx #15: a method named like its class keeps its name.
# jadx #1195, #780: string literals escape separators, specials and controls.
.class public Lt/d/Same;
.super Ljava/lang/Object;

.field public static final SEPS:Ljava/lang/String; = "  　퟿￰\u0000\u001f\u007f\u0085"

.method public constructor <init>()V
    .registers 1
    .annotation runtime Lt/d/Mark;
        value = "ctor"
    .end annotation
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method

.method public Same()V
    .registers 1
    return-void
.end method

.method public static call()V
    .registers 1
    new-instance v0, Lt/d/Same;
    invoke-direct {v0}, Lt/d/Same;-><init>()V
    invoke-virtual {v0}, Lt/d/Same;->Same()V
    return-void
.end method
