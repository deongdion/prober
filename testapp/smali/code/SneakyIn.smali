.class public Lt/smali/Sneaky$In;
.super Ljava/lang/Object;
.annotation system Ldalvik/annotation/EnclosingClass;
    value = Lt/smali/Sneaky;
.end annotation
.annotation system Ldalvik/annotation/InnerClass;
    accessFlags = 0x1
    name = "In"
.end annotation
.field final synthetic this$0:Lt/smali/Sneaky;
.method public constructor <init>(Lt/smali/Sneaky;)V
    .registers 2
    iput-object p1, p0, Lt/smali/Sneaky$In;->this$0:Lt/smali/Sneaky;
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
.method public boom(Ljava/lang/Throwable;)V
    .registers 2
    throw p1
.end method
