# A left-out register read after another one is written: left as it is.
.class public final enum Lt/smali/Reread;
.super Ljava/lang/Enum;

.field public static final enum ONE:Lt/smali/Reread;
.field private static final synthetic $VALUES:[Lt/smali/Reread;
.field public static LAST:Ljava/lang/Object;

.method static constructor <clinit>()V
    .registers 3
    new-instance v0, Lt/smali/Reread;
    const-string v1, "ONE"
    const/4 v2, 0
    invoke-direct {v0, v1, v2}, Lt/smali/Reread;-><init>(Ljava/lang/String;I)V
    sput-object v0, Lt/smali/Reread;->ONE:Lt/smali/Reread;
    filled-new-array {v0}, [Lt/smali/Reread;
    move-result-object v0
    sput-object v0, Lt/smali/Reread;->$VALUES:[Lt/smali/Reread;
    invoke-static {}, Ljava/lang/System;->lineSeparator()Ljava/lang/String;
    move-result-object v0
    sput-object v1, Lt/smali/Reread;->LAST:Ljava/lang/Object;

    return-void
.end method

.method private constructor <init>(Ljava/lang/String;I)V
    .registers 3
    invoke-direct {p0, p1, p2}, Ljava/lang/Enum;-><init>(Ljava/lang/String;I)V
    return-void
.end method

.method public static values()[Lt/smali/Reread;
    .registers 1
    sget-object v0, Lt/smali/Reread;->$VALUES:[Lt/smali/Reread;
    invoke-virtual {v0}, [Lt/smali/Reread;->clone()Ljava/lang/Object;
    move-result-object v0
    check-cast v0, [Lt/smali/Reread;
    return-object v0
.end method
