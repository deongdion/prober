# (review 197) An inner class: its constructors take the outer instance.
.class public Lt/smali/ThrO$A;
.super Ljava/lang/Object;
.annotation system Ldalvik/annotation/EnclosingClass;
    value = Lt/smali/ThrO;
.end annotation
.annotation system Ldalvik/annotation/InnerClass;
    accessFlags = 0x1
    name = "A"
.end annotation
.field final synthetic this$0:Lt/smali/ThrO;
.method public constructor <init>(Lt/smali/ThrO;I)V
    .registers 3
    iput-object p1, p0, Lt/smali/ThrO$A;->this$0:Lt/smali/ThrO;
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
