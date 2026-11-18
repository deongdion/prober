# A real inner (non-static) member class: its constructor takes the outer instance.
.class public Lt/d/Holder$I;
.super Ljava/lang/Object;

.annotation system Ldalvik/annotation/EnclosingClass;
    value = Lt/d/Holder;
.end annotation

.annotation system Ldalvik/annotation/InnerClass;
    accessFlags = 0x1
    name = "I"
.end annotation

.field final synthetic this$0:Lt/d/Holder;

.method public constructor <init>(Lt/d/Holder;)V
    .registers 2
    iput-object p1, p0, Lt/d/Holder$I;->this$0:Lt/d/Holder;
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
