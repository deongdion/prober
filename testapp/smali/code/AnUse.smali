# Annotations where their type's @Target does not take them are written as comments.
.class public Lt/smali/AnUse;
.super Ljava/lang/Object;
.annotation runtime Lt/smali/AnM;
.end annotation
.field public f:I
    .annotation runtime Lt/smali/AnM;
    .end annotation
.end field
.field public g:Ljava/lang/String;
    .annotation runtime Lt/smali/AnT;
    .end annotation
.end field
.method public constructor <init>()V
    .registers 1
    .annotation runtime Lt/smali/AnM;
    .end annotation
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
.method public static getF$annotations()V
    .registers 0
    .annotation runtime Lt/smali/AnP;
    .end annotation
    return-void
.end method
.method public m(I)V
    .registers 2
    .annotation runtime Lt/smali/AnM;
    .end annotation
    .param p1, "x"
        .annotation runtime Lt/smali/AnM;
        .end annotation
    .end param
    return-void
.end method
