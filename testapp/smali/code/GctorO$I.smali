# An inner class: its constructors take the outer instance, one parameter more than
# their calls write (its signature with it too); a call `this(a, b)` of the raw
# constructor is not cast as the generic one of two parameters with it would be.
.class public Lt/smali/GctorO$I;
.super Ljava/lang/Object;
.annotation system Ldalvik/annotation/EnclosingClass;
    value = Lt/smali/GctorO;
.end annotation
.annotation system Ldalvik/annotation/InnerClass;
    accessFlags = 0x1
    name = "I"
.end annotation
.annotation system Ldalvik/annotation/Signature;
    value = {
        "<T:",
        "Ljava/lang/Object;",
        ">",
        "Ljava/lang/Object;"
    }
.end annotation
.field final synthetic this$0:Lt/smali/GctorO;
.method public constructor <init>(Lt/smali/GctorO;Ljava/lang/Object;)V
    .registers 3
    .annotation system Ldalvik/annotation/Signature;
        value = {
            "(Lt/smali/GctorO;TT;)V"
        }
    .end annotation
    iput-object p1, p0, Lt/smali/GctorO$I;->this$0:Lt/smali/GctorO;
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
.method public constructor <init>(Lt/smali/GctorO;Ljava/lang/Object;Ljava/lang/Object;)V
    .registers 4
    iput-object p1, p0, Lt/smali/GctorO$I;->this$0:Lt/smali/GctorO;
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
.method public constructor <init>(Lt/smali/GctorO;Ljava/lang/Object;Ljava/lang/Object;Ljava/lang/Object;)V
    .registers 5
    invoke-direct {p0, p1, p2, p3}, Lt/smali/GctorO$I;-><init>(Lt/smali/GctorO;Ljava/lang/Object;Ljava/lang/Object;)V
    return-void
.end method
